//! AEGIS V1 phase 5 end to end: mode DÉMO with the real engine, the real protocol over TCP and
//! the simulated terminal (TEST ADAPTER, accelerated market clock). Orders really go through
//! the protocol to the simulated broker. This is NOT a connection to a real MetaTrader 5.
//!
//! The AEGIS 4.1 strategies stay in the research stage here (no evidence seeded): in DEMO AUTO
//! they cannot send anything, so every order seen comes from V1.

use aegis_core::view::EngineView;
use aegis_core::{resolve_shared_key, start, Command, EngineConfig, EngineHandle};
use aegis_simterminal::{spawn, Fault, PriceFeed, SimControl, SimHandle, SimTerminalConfig, SIM_SYMBOL};
use aegis_types::*;
use aegis_v1::{V1Mode, V1Settings, Verdict};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("aegis-v1-demo-{name}-{}", new_id("t")));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn config(dir: &std::path::Path) -> EngineConfig {
    let mut cfg = EngineConfig::default();
    cfg.engine.data_dir = dir.to_path_buf();
    cfg.bridge.listen = "127.0.0.1:0".into();
    cfg.bridge.shared_key_env = "AEGIS_E2E_KEY_NOT_SET".into();
    cfg.news.enabled = false;
    cfg.news_intel.enabled = false;
    cfg.collect.enabled = false;
    cfg
}

/// Price always rising by one point per tick: M1 and M2 green at every window → BUY.
/// One tick every 2 s of market time, 50 ticks per real second: one market minute ≈ 0.6 s.
fn sim(h: &EngineHandle, cfg: &EngineConfig) -> SimTerminalConfig {
    let (psk, _) = resolve_shared_key(cfg).unwrap();
    let mut s = SimTerminalConfig::new(&h.bridge_addr.to_string(), &psk);
    s.feed = PriceFeed::Script((0..20_000).map(|i| 1.1000 + i as f64 * 0.00001).collect());
    s.sim_ms_per_tick = 2_000;
    s.tick_interval_ms = 20;
    s.start_paused = true;
    s
}

async fn wait_for(h: &EngineHandle, what: &str, f: impl Fn(&EngineView) -> bool) -> Arc<EngineView> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    loop {
        let v = h.snapshot();
        if f(&v) {
            return v;
        }
        if tokio::time::Instant::now() > deadline {
            let logs: Vec<String> = v.logs.iter().take(40).map(|l| format!("[{}] {}", l.source, l.text)).collect();
            panic!("timeout waiting for: {what}\nv1: {:#?}\norders: {:#?}\nrecent engine log:\n{}", v.v1.counts, v.v1.orders, logs.join("\n"));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn base(max_positions: u32, reentry_min: u32, tp_points: f64) -> V1Settings {
    V1Settings { symbol: SIM_SYMBOL.into(), window_s: 5, max_positions, reentry_min, tp_points, ..Default::default() }
}

/// Engine + simulator connected (ticks paused), DEMO AUTO, V1 switched to DÉMO.
async fn demo_rig(name: &str, s: V1Settings, before_start: impl FnOnce(&SimHandle)) -> (PathBuf, EngineConfig, EngineHandle, SimHandle) {
    let dir = temp_dir(name);
    s.save(&dir).unwrap();
    let cfg = config(&dir);
    let h = start(cfg.clone()).await.unwrap();
    // Without a connected account, DÉMO is refused.
    let e = h.command(Command::V1SetSettings(V1Settings { mode: V1Mode::Demo, ..s.clone() })).await.unwrap_err();
    assert!(e.contains("aucun compte connecté"), "{e}");
    let t = spawn(sim(&h, &cfg));
    wait_for(&h, "simulator connected", |v| v.connection.is_some() && v.account.is_some() && !v.specs.is_empty()).await;
    h.command(Command::SetMode { mode: Mode::DemoAuto, confirmation: String::new() }).await.unwrap();
    let reply = h.command(Command::V1SetSettings(V1Settings { mode: V1Mode::Demo, ..s })).await.unwrap();
    assert!(reply.contains("mode DÉMO"), "{reply}");
    before_start(&t);
    t.control.send(SimControl::PauseTicks(false)).await.unwrap();
    (dir, cfg, h, t)
}

fn minute_of(cid: &str) -> i64 {
    cid.rsplit('-').next().unwrap().parse().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v1_demo_sends_entries_without_stop_up_to_the_cap_and_never_closes_them() {
    let (dir, _cfg, h, t) = demo_rig("cap", base(3, 2, 100_000.0), |_| {}).await;

    let v = wait_for(&h, "3 V1 positions then a blocked entry", |v| {
        v.v1.positions.len() == 3
            && v.v1.decisions.iter().any(|d| d.decision.as_ref().unwrap().reasons.iter().any(|r| r.contains("déjà ouverte(s) ou en cours d'envoi")))
    })
    .await;
    // Only V1 orders, each one a distinct minute, each sent once, at least 2 minutes apart.
    assert_eq!(v.positions.len(), 3, "{:#?}", v.positions);
    let mut cids: Vec<String> = v.positions.iter().map(|p| p.comment.clone()).collect();
    cids.sort();
    for p in &v.positions {
        assert!(p.comment.starts_with("v1-EURUSD.sim-"), "{}", p.comment);
        assert_eq!(p.sl, 0.0, "aucun stop-loss individuel");
        assert!(p.tp > p.price_open, "TP au-dessus du prix d'un BUY");
        assert_eq!(p.side, Side::Buy);
        assert!((p.volume - 0.01).abs() < 1e-9);
    }
    for w in cids.windows(2) {
        assert!(minute_of(&w[1]) - minute_of(&w[0]) >= 2, "délai de nouvelle entrée non respecté : {cids:?}");
    }
    let unique: HashSet<&String> = v.orders.iter().map(|o| &o.cid).collect();
    assert_eq!(unique.len(), v.orders.len(), "un ordre par identifiant");
    assert!(v.orders.iter().all(|o| o.cid.starts_with("v1-") && o.sl == 0.0 && o.tp > 0.0));
    assert_eq!(v.v1.counts.sent, 3, "{:#?}", v.v1.counts);
    assert_eq!(v.v1.counts.filled, 3);
    assert!(v.v1.execution.contains("ENVOYÉES"), "{}", v.v1.execution);
    assert!(v.v1.execution_block.is_none());
    let sent: Vec<_> = v.v1.decisions.iter().filter(|d| d.action.contains("ENVOYÉ")).collect();
    assert_eq!(sent.len(), 3);
    assert!(sent.iter().all(|d| d.decision.as_ref().unwrap().verdict == Verdict::Enter));

    // The missing-stop guard does not touch V1 positions (grace 5 s): exemption recorded, no
    // stop restored, nothing closed.
    tokio::time::sleep(Duration::from_secs(7)).await;
    let v = h.snapshot();
    assert_eq!(v.positions.len(), 3);
    assert!(v.positions.iter().all(|p| p.sl == 0.0));
    assert!(v.commands.is_empty(), "aucune modification ni clôture : {:#?}", v.commands);
    assert!(v.logs.iter().any(|l| l.source == "v1" && l.text.contains("garde du stop-loss non appliquée")));
    assert!(!v.logs.iter().any(|l| l.text.contains("réinstallation du stop")));
    assert!(v.audit.iter().any(|a| a.event == "v1_stop_guard_exempt"), "exemption tracée dans l'audit");

    // Emergency stop: no new entry; positions kept (policy « keep », default).
    h.command(Command::Kill { reason: "essai V1".into() }).await.unwrap();
    let v = wait_for(&h, "V1 blocked by the emergency stop", |v| {
        v.v1.decisions.first().and_then(|d| d.decision.as_ref()).is_some_and(|d| d.reasons.iter().any(|r| r.contains("arrêt d'urgence engagé")))
    })
    .await;
    assert_eq!(v.positions.len(), 3);
    assert_eq!(v.v1.counts.sent, 3);

    let _ = t.stop().await;
    h.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v1_demo_positions_close_at_their_take_profit_and_v1_enters_again() {
    // 60 points ≈ 2 market minutes at one point per tick.
    let (dir, _cfg, h, t) = demo_rig("tp", base(5, 1, 60.0), |_| {}).await;
    let v = wait_for(&h, "2 take-profits", |v| v.v1.counts.closed_tp >= 2 && v.v1.counts.sent >= 3).await;
    let closed: Vec<_> = v.v1.orders.iter().filter(|o| o.status == "fermé").collect();
    assert!(closed.len() >= 2, "{:#?}", v.v1.orders);
    for o in &closed {
        assert!(o.result.unwrap() > 0.0, "fermé au TP avec un gain : {o:#?}");
        assert!(o.ticket.is_some());
    }
    assert!(v.logs.iter().any(|l| l.source == "v1" && l.text.contains("fermée au take-profit")));
    // Never more than 5 V1 positions at once, and nothing closed by AEGIS itself.
    assert!(v.positions.len() <= 5);
    assert!(v.commands.is_empty(), "{:#?}", v.commands);
    let _ = t.stop().await;
    h.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v1_demo_rejection_lost_answer_and_restart_never_give_a_duplicate() {
    // One position at most: an unconfirmed order must count, or a second one would go.
    let (dir, cfg, h, t) = demo_rig("dup", base(1, 1, 100_000.0), |t| {
        t.control.try_send(SimControl::Fault(Fault::Reject(10019))).unwrap();
    })
    .await;
    // 1. Rejected by the broker: reported, nothing open, the re-entry clock is not moved.
    let v = wait_for(&h, "rejected V1 order", |v| v.v1.counts.rejected >= 1).await;
    let rejected = v.v1.orders.iter().find(|o| o.status == "rejeté").expect("ordre rejeté dans la vue").clone();
    assert!(rejected.message.contains("10019"), "{rejected:#?}");
    assert!(v.v1.last_entry_ts.is_none(), "un ordre rejeté ne compte pas comme entrée");
    // 2. Next order: its answer is lost (executed silently). Until the account shows it, it
    // counts as a position: no second order.
    t.control.send(SimControl::Fault(Fault::ExecuteSilently)).await.unwrap();
    let v = wait_for(&h, "one V1 position on the account", |v| v.v1.positions.len() == 1).await;
    let first = v.positions[0].comment.clone();
    // Its answer never came: the account (reconciliation) proved the execution.
    let v = wait_for(&h, "lost answer settled by reconciliation", |v| v.v1.orders.iter().any(|o| o.cid == first && o.status == "exécuté" && o.message.contains("réconciliation"))).await;
    assert_eq!(v.positions.len(), 1);
    let v = wait_for(&h, "entries blocked by the cap for 3 minutes", |v| {
        v.v1.decisions.iter().filter(|d| d.decision.as_ref().unwrap().reasons.iter().any(|r| r.contains("1 position(s) V1 déjà ouverte(s)"))).count() >= 3
    })
    .await;
    assert_eq!(v.positions.len(), 1, "{:#?}", v.positions);
    assert_eq!(v.positions[0].comment, first);
    let sent_before = v.v1.counts.sent;
    let last_evaluated = v.v1.last_evaluated_m1.unwrap();
    let _ = t.stop().await;
    h.shutdown().await;

    // 3. Restart on the same data: the minutes already evaluated are never evaluated again,
    // so no order can repeat; the orders table keeps one row per minute.
    let h = start(cfg.clone()).await.unwrap();
    assert_eq!(h.snapshot().v1.settings.mode, V1Mode::Demo);
    assert!(h.snapshot().v1.last_evaluated_m1 >= Some(last_evaluated));
    // The engine boots in MONITOR: V1 in DÉMO sends nothing and says why.
    let t = spawn(sim(&h, &cfg));
    wait_for(&h, "simulator connected again", |v| v.account.is_some() && !v.specs.is_empty()).await;
    t.control.send(SimControl::PauseTicks(false)).await.unwrap();
    let v = wait_for(&h, "an entry not sent in MONITOR", |v| v.v1.decisions.iter().any(|d| d.action.contains("NON envoyée") && d.action.contains("MONITOR"))).await;
    assert!(v.positions.is_empty());
    for d in &v.v1.decisions {
        assert!(d.evaluation.as_ref().unwrap().m1_open_ts > last_evaluated, "minute réévaluée après redémarrage");
    }
    assert!(v.v1.execution_block.as_ref().unwrap().contains("MONITOR"));
    let _ = t.stop().await;
    h.shutdown().await;
    let store = aegis_data::Store::open(&dir.join("aegis.db")).await.unwrap();
    let orders = store.recent_orders(100).await.unwrap();
    let v1: Vec<_> = orders.iter().filter(|o| o.cid.starts_with("v1-")).collect();
    assert_eq!(v1.len() as u64, sent_before, "{v1:#?}");
    let unique: HashSet<&String> = v1.iter().map(|o| &o.cid).collect();
    assert_eq!(unique.len(), v1.len());
    assert!(v1.iter().any(|o| o.status == "rejected"));
    assert!(v1.iter().any(|o| o.status == "filled"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Phase 6 control centre: « Démarrer le mode démo » and « Arrêter la stratégie » as single
/// commands, with their refusals.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v1_control_centre_start_demo_and_stop_keep_positions() {
    // Wire format used by the desktop app.
    let c: Command = serde_json::from_value(serde_json::json!({ "type": "v1_demo_start" })).unwrap();
    assert!(matches!(c, Command::V1DemoStart));
    let c: Command = serde_json::from_value(serde_json::json!({ "type": "v1_stop" })).unwrap();
    assert!(matches!(c, Command::V1Stop));

    let dir = temp_dir("control");
    // Room for a second entry, 3 market minutes later (≈ 1.8 s real): the stop comes first.
    let s = base(2, 3, 100_000.0);
    s.save(&dir).unwrap();
    let cfg = config(&dir);
    let h = start(cfg.clone()).await.unwrap();
    let e = h.command(Command::V1DemoStart).await.unwrap_err();
    assert!(e.contains("aucun compte connecté"), "{e}");
    assert_eq!(h.snapshot().mode, Mode::Monitor);

    let t = spawn(sim(&h, &cfg));
    wait_for(&h, "simulator connected", |v| v.connection.is_some() && v.account.is_some() && !v.specs.is_empty()).await;

    // Emergency stop engaged: refused, nothing changed.
    h.command(Command::Kill { reason: "essai centre de contrôle".into() }).await.unwrap();
    let e = h.command(Command::V1DemoStart).await.unwrap_err();
    assert!(e.contains("arrêt d'urgence engagé"), "{e}");
    let v = h.snapshot();
    assert_eq!(v.mode, Mode::Monitor);
    assert_eq!(v.v1.settings.mode, V1Mode::Backtest);
    h.command(Command::ResetKill { phrase: "RESET AEGIS".into() }).await.unwrap();

    let reply = h.command(Command::V1DemoStart).await.unwrap();
    assert!(reply.contains("mode DÉMO V1 démarré sur le SIMULATEUR"), "{reply}");
    assert!(!reply.contains("aucun ordre ne partira"), "{reply}");
    let v = h.snapshot();
    assert_eq!(v.mode, Mode::DemoAuto);
    assert_eq!(v.v1.settings.mode, V1Mode::Demo);
    assert_eq!(V1Settings::load(&dir).unwrap().unwrap().mode, V1Mode::Demo, "mode DÉMO enregistré");
    assert!(v.audit.iter().any(|a| a.event == "v1_demo_start"));

    t.control.send(SimControl::PauseTicks(false)).await.unwrap();
    wait_for(&h, "one V1 position", |v| v.v1.positions.len() == 1).await;

    let reply = h.command(Command::V1Stop).await.unwrap();
    assert!(reply.contains("moteur en MONITOR") && reply.contains("V1 en BACKTEST"), "{reply}");
    assert!(reply.contains("1 position(s) V1 ouverte(s) conservée(s)"), "{reply}");
    let v = h.snapshot();
    assert_eq!(v.mode, Mode::Monitor);
    assert_eq!(v.v1.settings.mode, V1Mode::Backtest);
    assert_eq!(V1Settings::load(&dir).unwrap().unwrap().mode, V1Mode::Backtest);
    let sent = v.v1.counts.sent;
    assert_eq!(sent, 1);

    // Observation only from now on: later entries are « entrerait », nothing sent, the
    // position stays open with its TP.
    let before = v.v1.counts.would_enter;
    let v = wait_for(&h, "an observed entry after the stop", |v| v.v1.counts.would_enter > before).await;
    assert_eq!(v.v1.counts.sent, sent);
    assert_eq!(v.positions.len(), 1);
    assert!(v.positions[0].tp > 0.0);
    assert!(v.commands.is_empty(), "aucune clôture : {:#?}", v.commands);

    let reply = h.command(Command::V1Stop).await.unwrap();
    assert!(reply.starts_with("V1 déjà arrêtée"), "{reply}");
    let _ = t.stop().await;
    h.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
