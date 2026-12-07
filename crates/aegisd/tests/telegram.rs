//! Telegram bot: parsing, authorization, rate limiting, and answers built from the view of a
//! REAL engine connected to the SIMULATOR (test adapter). No call to Telegram is made here:
//! the transport needs a bot token and is verified by hand (docs/TELEGRAM.md).

use aegis_core::{resolve_shared_key, start, EngineConfig};
use aegisd::telegram::{answer, authorized, mask_login, parse_command, BotCommand, Notifier, RateLimiter};
use aegis_types::{new_id, now_ms};
use std::time::Duration;

#[test]
fn commands_are_parsed_with_or_without_the_bot_name() {
    assert_eq!(parse_command("/status"), Some(BotCommand::Status));
    assert_eq!(parse_command("  /Results@AegisBot  extra"), Some(BotCommand::Results));
    assert_eq!(parse_command("/connexion"), Some(BotCommand::Connection));
    assert_eq!(parse_command("/start"), Some(BotCommand::Help));
    assert_eq!(parse_command("/buy EURUSD"), Some(BotCommand::Unknown("buy".into())));
    assert_eq!(parse_command("bonjour"), None);
    assert_eq!(parse_command(""), None);
}

#[test]
fn only_listed_users_in_a_private_chat_are_answered() {
    let allowed = [111_222_333];
    assert!(authorized(&allowed, 111_222_333, "private"));
    assert!(!authorized(&allowed, 999, "private"));
    assert!(!authorized(&allowed, 111_222_333, "group"), "a group would expose the account to its members");
    assert!(!authorized(&[], 111_222_333, "private"));
    assert_eq!(mask_login(5_059_844_536), "***536");
    assert_eq!(mask_login(12), "***");
}

#[test]
fn notifications_are_rate_limited_and_deduplicated() {
    let mut rl = RateLimiter::new(2);
    assert!(rl.allow("a", 0));
    assert!(!rl.allow("a", 1_000), "same text within 10 minutes");
    assert!(rl.allow("b", 2_000));
    assert!(!rl.allow("c", 3_000), "third message in the same minute");
    assert!(rl.allow("c", 61_000));
    assert!(rl.allow("a", 601_000));
    assert_eq!(rl.dropped, 2);
}

#[test]
fn configuration_refuses_a_bot_without_allowed_users_or_with_unknown_events() {
    let mut c = EngineConfig::default();
    c.telegram.bot_enabled = true;
    assert!(c.validate().is_err());
    c.telegram.allowed_user_ids = vec![42];
    assert!(c.validate().is_ok());
    c.telegram.notify.push("trade".into());
    assert!(c.validate().is_err());
    // Defaults: the bot is off and the token is never in the file.
    let d = EngineConfig::default();
    assert!(!d.telegram.bot_enabled);
    assert!(!d.to_toml().to_lowercase().contains("bot_token"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn answers_come_from_the_engine_and_say_when_it_is_the_simulator() {
    let dir = std::env::temp_dir().join(format!("aegis-telegram-{}", new_id("t")));
    let mut cfg = EngineConfig::default();
    cfg.engine.data_dir = dir.clone();
    cfg.bridge.listen = "127.0.0.1:0".into();
    cfg.bridge.shared_key_env = "AEGIS_TELEGRAM_TEST_KEY_NOT_SET".into();
    cfg.news.enabled = false;
    cfg.news_intel.enabled = false;
    let engine = start(cfg.clone()).await.unwrap();

    // Disconnected: nothing invented.
    let v = engine.snapshot();
    let s = answer(&BotCommand::Status, &v, now_ms());
    assert!(s.contains("DÉCONNECTÉ") && s.contains("Compte : inconnu"), "{s}");
    let c = answer(&BotCommand::Connection, &v, now_ms());
    assert!(c.contains("nouvelles entrées sont bloquées"), "{c}");
    assert!(answer(&BotCommand::Positions, &v, now_ms()).contains("Aucune position"));
    assert!(answer(&BotCommand::Results, &v, now_ms()).contains("inconnu"));
    let mut n = Notifier::default();
    let all: Vec<String> = ["connection", "positions", "orders", "protections", "backtests"].map(String::from).to_vec();
    assert!(n.events(&v, now_ms(), &all, 0).is_empty(), "the first look only records the state");

    // Connected to the simulator.
    let (psk, _) = resolve_shared_key(&cfg).unwrap();
    let sim = aegis_simterminal::spawn(aegis_simterminal::SimTerminalConfig::new(&engine.bridge_addr.to_string(), &psk).with_synthetic_history(300, now_ms(), 3));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let v = engine.snapshot();
        if v.account.is_some() && v.connection.as_ref().is_some_and(|c| c.link.answered >= 1) {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "simulator never connected");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let v = engine.snapshot();
    let s = answer(&BotCommand::Status, &v, now_ms());
    assert!(s.starts_with("⚠ SIMULATEUR"), "{s}");
    assert!(s.contains("MONITOR"));
    let login = v.connection.as_ref().unwrap().login.to_string();
    for cmd in [BotCommand::Status, BotCommand::Connection, BotCommand::Results, BotCommand::Positions, BotCommand::History, BotCommand::Performance, BotCommand::Risk, BotCommand::Help] {
        let text = answer(&cmd, &v, now_ms());
        assert!(!text.contains(&login), "{cmd:?} must not show the full account number");
        assert!(text.chars().count() < 4000, "{cmd:?} fits one Telegram message");
    }
    let c = answer(&BotCommand::Connection, &v, now_ms());
    assert!(c.contains("Aller-retour AEGIS↔MT5 (local, hors broker)"), "{c}");
    let r = answer(&BotCommand::Risk, &v, now_ms());
    assert!(r.contains("ne peut pas modifier"), "{r}");
    let ev = n.events(&v, now_ms(), &all, 0);
    assert!(ev.iter().any(|e| e.contains("[SIMULATEUR]") && e.contains("MT5 connecté")), "{ev:?}");

    sim.stop().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while engine.snapshot().connection.is_some() {
        assert!(tokio::time::Instant::now() < deadline, "disconnection not seen");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let ev = n.events(&engine.snapshot(), now_ms(), &all, 0);
    assert!(ev.iter().any(|e| e.contains("MT5 déconnecté") && e.contains("bloquées")), "{ev:?}");
    engine.shutdown().await;
}
