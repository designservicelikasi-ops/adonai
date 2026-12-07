//! End-to-end tests of the Strategy Studio, the objectives, the profiles and the assistant:
//! the real engine, the real protocol over TCP, the simulated terminal (TEST ADAPTER).

use aegis_core::view::EngineView;
use aegis_core::{resolve_shared_key, start, Command, EngineConfig, EngineHandle};
use aegis_simterminal::{spawn, PriceFeed, SimControl, SimTerminalConfig, SIM_SYMBOL};
use aegis_types::*;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("aegis-studio-{name}-{}", new_id("t")));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn config(dir: &PathBuf) -> EngineConfig {
    let mut cfg = EngineConfig::default();
    cfg.engine.data_dir = dir.clone();
    cfg.engine.signal_timeframes = vec![Timeframe::M5];
    cfg.engine.history_bars = 300;
    cfg.bridge.listen = "127.0.0.1:0".into();
    cfg.bridge.shared_key_env = "AEGIS_E2E_KEY_NOT_SET".into();
    cfg.execution.result_timeout_ms = 4_000;
    cfg.execution.reconcile_grace_ms = 1_000;
    cfg.news.enabled = false;
    cfg.news_intel.enabled = false;
    cfg.risk.max_slippage_points = 1_000.0;
    cfg
}

fn quiet_history(bars: usize) -> Vec<Candle> {
    let tf = Timeframe::M5;
    let end = tf.bucket(now_ms());
    (0..bars)
        .map(|i| {
            let c = if i % 2 == 0 { 1.1002 } else { 1.0998 };
            let o = if i % 2 == 0 { 1.0998 } else { 1.1002 };
            Candle { open_ts: end - (bars - i) as i64 * tf.millis(), open: o, high: 1.1004, low: 1.0996, close: c, tick_volume: 20, spread_points: 10.0 }
        })
        .collect()
}

async fn wait_for(h: &EngineHandle, what: &str, f: impl Fn(&EngineView) -> bool) -> Arc<EngineView> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let v = h.snapshot();
        if f(&v) {
            return v;
        }
        if tokio::time::Instant::now() > deadline {
            let logs: Vec<String> = v.logs.iter().filter(|l| l.source != "strategy").take(40).map(|l| format!("[{}] {}", l.source, l.text)).collect();
            let sigs: Vec<String> = v.studio.signals.iter().take(8).map(|s| format!("{} {} {:?} {:?}", s.launch_id, s.state.label(), s.reasons, s.rejections)).collect();
            let runners: Vec<String> = v.studio.runners.iter().map(|r| r.to_string().chars().take(600).collect()).collect();
            let decs: Vec<String> = v.decisions.iter().take(5).map(|d| format!("{} {} {} {:?}", d.strategy_id, d.reason, d.outcome, d.failures())).collect();
            panic!("timeout waiting for: {what}\nlog:\n{}\nstudio signals:\n{}\nrunners:\n{}\ndecisions:\n{}\nlaunches: {:?}", logs.join("\n"), sigs.join("\n"), runners.join("\n"), decs.join("\n"), v.studio.launches.iter().map(|l| (&l.launch_id, l.kind, l.active, l.paused)).collect::<Vec<_>>());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn must(h: &EngineHandle, c: Command) -> String {
    match h.command(c.clone()).await {
        Ok(m) => m,
        Err(e) => {
            let v = h.snapshot();
            let logs: Vec<String> = v.logs.iter().take(20).map(|l| format!("[{}] {}", l.source, l.text)).collect();
            panic!("command {c:?} failed: {e}\nlog:\n{}", logs.join("\n"));
        }
    }
}

/// A rule strategy: buy while the 2 s tick velocity is above 2 points/s and the spread small.
fn rally_rules() -> serde_json::Value {
    json!({
        "name": "Rallye test",
        "buy": { "combine": "all", "conditions": [
            { "measure": "velocity_2s", "op": "gt", "value": 2.0 },
            { "measure": "spread_points", "op": "lt", "value": 10.0 }
        ] }
    })
}

/// UTC weekday names starting from 1970-01-01 (a Thursday).
fn weekday(ts: i64, shift: i64) -> String {
    ["thu", "fri", "sat", "sun", "mon", "tue", "wed"][((ts / 86_400_000 + shift).rem_euclid(7)) as usize].to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_research_strategy_launched_by_hand_trades_in_demo_and_every_state_is_explained() {
    let dir = temp_dir("launch");
    let mut cfg = config(&dir);
    cfg.risk.min_net_expected_profit = 0.01;
    cfg.risk.commission_per_lot_round_turn = 0.0;
    cfg.risk.risk_per_trade_pct = 0.05;
    cfg.tick.entry_min_interval_ms = 300;
    // Entries allowed tomorrow only: the first signals must end in RISK BLOCKED.
    cfg.risk.allowed_weekdays = vec![weekday(now_ms(), 1)];
    let h = start(cfg.clone()).await.unwrap();
    let (psk, _) = resolve_shared_key(&cfg).unwrap();
    let mut s = SimTerminalConfig::new(&h.bridge_addr.to_string(), &psk);
    s.history = quiet_history(300);
    let mut script: Vec<f64> = (0..300).map(|i| if i % 2 == 0 { 1.10000 } else { 1.10001 }).collect();
    script.extend((1..=1_800).map(|i| 1.10001 + i as f64 * 0.00001));
    s.feed = PriceFeed::Script(script);
    s.spread_points = 2.0;
    s.tick_interval_ms = 30;
    s.sim_ms_per_tick = 100;
    s.start_paused = true;
    let sim = spawn(s);
    wait_for(&h, "simulator connected", |v| v.connection.is_some() && v.account.is_some() && !v.specs.is_empty()).await;

    // 1. a personal rule strategy, saved and versioned
    let msg = must(&h, Command::StrategySave { id: None, name: Some("Rallye test".into()), base: None, params: rally_rules(), note: String::new() }).await;
    assert!(msg.contains("version 1"), "{msg}");
    let v = h.snapshot();
    let id = v.studio.definitions.iter().find(|d| d.kind == "rules").map(|d| d.id.clone()).expect("rule strategy saved");
    assert!(id.starts_with("custom_"));
    assert_eq!(v.studio.definitions.iter().filter(|d| d.kind == "named").count(), 7, "V1–V6 and BASE M1/M2 COULEUR are always there");
    assert!(v.tick.strategies.iter().all(|s| s.stage == "research"), "no strategy is validated or Champion");

    // 2. launched by hand in DEMO from MONITOR (the launch obtains the DEMO grant) and in FORWARD
    let preview: serde_json::Value = serde_json::from_str(&must(&h, Command::LaunchPreview { id: id.clone(), kind: aegis_core::studio::LaunchKind::Demo, symbols: vec![SIM_SYMBOL.into()] }).await).unwrap();
    assert_eq!(preview["confirmation_required"], false);
    assert!(preview["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("Quick Lab")));
    let launch = |kind| Command::LaunchStrategy { id: id.clone(), kind, symbols: vec![SIM_SYMBOL.into()], confirmation: String::new(), duration_minutes: None, probability_gate: false, note: "essai".into() };
    must(&h, launch(aegis_core::studio::LaunchKind::Demo)).await;
    must(&h, launch(aegis_core::studio::LaunchKind::Forward)).await;
    let dup = h.command(launch(aegis_core::studio::LaunchKind::Demo)).await;
    assert!(dup.is_err_and(|e| e.contains("déjà lancée")));
    let v = h.snapshot();
    assert_eq!(v.mode, Mode::DemoAuto, "the demo launch granted DEMO autonomy");
    let demo = v.studio.launches.iter().find(|l| l.kind == aegis_core::studio::LaunchKind::Demo).unwrap().launch_id.clone();
    let fwd = v.studio.launches.iter().find(|l| l.kind == aegis_core::studio::LaunchKind::Forward).unwrap().launch_id.clone();
    assert_eq!(v.objectives.account_banner, "SIMULATEUR");
    sim.control.send(SimControl::PauseTicks(false)).await.unwrap();

    // 3. the risk limits still apply: RISK BLOCKED, with the reason
    let v = wait_for(&h, "RISK BLOCKED on the weekday limit", |v| v.studio.signals.iter().any(|s| s.launch_id == demo && s.state == aegis_core::studio::SignalState::RiskBlocked)).await;
    let blocked = v.studio.signals.iter().find(|s| s.launch_id == demo && s.state == aegis_core::studio::SignalState::RiskBlocked).unwrap();
    assert!(blocked.rejections.iter().any(|r| r.contains("jours autorisés")), "{:?}", blocked.rejections);
    assert!(v.studio.signals.iter().any(|s| s.state == aegis_core::studio::SignalState::Wait), "WAIT before the rally");

    // 4. limit lifted: the order goes, though the strategy is at the research stage and has no
    //    validated probability (both checks reported, not blocking, for a manual launch)
    let mut rc = v.risk_config.clone();
    rc.allowed_weekdays.clear();
    must(&h, Command::SetRiskConfig(rc)).await;
    let v = wait_for(&h, "order sent by the launch", |v| v.studio.signals.iter().any(|s| s.launch_id == demo && s.order_cid.is_some())).await;
    let sig = v.studio.signals.iter().find(|s| s.launch_id == demo && s.order_cid.is_some()).unwrap().clone();
    assert_eq!(sig.state, aegis_core::studio::SignalState::Buy);
    assert!(!sig.evidence.is_empty() && sig.score.is_some());
    let d = v.decisions.iter().find(|d| Some(&d.decision_id) == sig.decision_id.as_ref()).expect("decision recorded").clone();
    assert!(d.engine_checks.iter().any(|c| c.name == "lancement_manuel" && c.passed));
    assert!(!d.engine_checks.iter().any(|c| c.name == "stade_strategie"), "the research stage does not block a manual launch");
    let p = d.assessment.checks.iter().find(|c| c.name == "seuil_probabilite").expect("probability check reported");
    assert!(p.passed && p.detail.contains("informatif"), "{}", p.detail);
    assert!(v.profiles.history.iter().any(|c| c.what == "configuration de risque" && c.fields.iter().any(|f| f.0 == "allowed_weekdays")), "the change is in the history");

    // 5. forward test: simulated positions only, results kept per launch
    let v = wait_for(&h, "forward trade closed", |v| v.studio.forward.get(&fwd).is_some_and(|f| f.trades >= 1)).await;
    assert!(v.studio.forward[&fwd].last.iter().all(|t| t.launch_id == fwd));
    assert!(!v.decisions.iter().any(|d| d.reason.contains(&fwd)), "a forward launch never reaches the order pipeline");

    // 6. objectives: a reached daily target stops new entries (check « objectifs »)
    let v = wait_for(&h, "a launched trade closed", |v| v.day.as_ref().is_some_and(|d| d.closed_trades >= 1)).await;
    let realized = v.day.as_ref().unwrap().realized_net();
    assert!(realized > 0.0, "the rally reached the target: {realized}");
    let o = aegis_core::profiles::Objectives { enabled: true, daily: Some(aegis_core::profiles::Target { value: realized / 2.0, unit: aegis_core::profiles::TargetUnit::Amount }), ..Default::default() };
    let msg = must(&h, Command::SetObjectives(o)).await;
    assert!(msg.contains("objectif de la configuration de risque est désactivé"), "{msg}");
    let v = wait_for(&h, "entries blocked by the objective", |v| v.objectives.blocks_entries && v.objectives.targets.first().is_some_and(|t| t.reached)).await;
    assert!(!v.risk_config.daily_goal.enabled);
    assert_eq!(v.objectives.execution_banner, "EXÉCUTION SUSPENDUE");
    let v = wait_for(&h, "decision refused by the objectives", |v| v.decisions.iter().any(|d| d.strategy_id == id && d.engine_checks.iter().any(|c| c.name == "objectifs" && !c.passed))).await;
    assert!(v.alerts.iter().any(|a| a.source == "objectives"), "reaching the objective is notified");

    // 7. stopping the launch revokes the autonomy it created; positions stay managed
    let msg = must(&h, Command::StopLaunch { launch_id: demo.clone(), reason: "fin de l'essai".into() }).await;
    assert!(msg.contains("révoquée"), "{msg}");
    assert_eq!(h.snapshot().mode, Mode::Monitor);
    sim.stop().await;
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quick_lab_v6_assistant_and_profiles_work_on_the_real_engine_and_survive_a_restart() {
    let dir = temp_dir("lab");
    let mut cfg = config(&dir);
    cfg.ticklab.batch_ticks = 500;
    let h = start(cfg.clone()).await.unwrap();
    let (psk, _) = resolve_shared_key(&cfg).unwrap();
    let mut s = SimTerminalConfig::new(&h.bridge_addr.to_string(), &psk);
    s.history = quiet_history(300);
    s.feed = PriceFeed::Synthetic { seed: 7 };
    s.tick_interval_ms = 2;
    s.sim_ms_per_tick = 100;
    let sim = spawn(s);
    wait_for(&h, "simulator connected", |v| v.connection.is_some() && v.account.is_some() && !v.specs.is_empty()).await;

    // 1. V6 in forward: every evaluation says which strategy is active and why
    must(&h, Command::LaunchStrategy { id: aegis_tick::named::V6.into(), kind: aegis_core::studio::LaunchKind::Forward, symbols: vec![SIM_SYMBOL.into()], confirmation: String::new(), duration_minutes: None, probability_gate: false, note: String::new() }).await;
    assert_eq!(h.snapshot().mode, Mode::Monitor, "a forward launch needs no autonomy");
    let v = wait_for(&h, "V6 evaluations", |v| v.studio.signals.iter().filter(|s| s.strategy_id == aegis_tick::named::V6).count() >= 3).await;
    let s6 = v.studio.signals.iter().find(|s| s.strategy_id == aegis_tick::named::V6 && s.state != aegis_core::studio::SignalState::DataInvalid).expect("a valid V6 evaluation");
    assert!(s6.reasons.iter().any(|r| r.starts_with("V6: régime")), "{:?}", s6.reasons);
    assert_eq!(v.objectives.activity_banner, "SIMULATION");

    // 2. Quick Lab on the archived (simulator) ticks
    wait_for(&h, "ticks archived", |v| v.tick.lab.stats.ticks >= 1_500).await;
    let msg = must(&h, Command::QuickLab(aegis_core::studio::QuickLabRequest { id: None, params: Some(rally_rules()), base: None, symbol: SIM_SYMBOL.into(), hours: 0, data_origin: "synthetic".into() })).await;
    assert!(msg.contains("terminé"), "{msg}");
    let v = wait_for(&h, "Quick Lab report published", |v| v.studio.quicklab.as_ref().is_some_and(|q| !q["backtest"].is_null()) && !v.studio.quicklab_running).await;
    let ql = v.studio.quicklab.clone().expect("report");
    let steps: Vec<&str> = ql["steps"].as_array().unwrap().iter().map(|s| s["step"].as_str().unwrap()).collect();
    for step in ["validation_technique", "verification_logique", "analyse_ticks_actuels", "test_historique"] {
        assert!(steps.contains(&step), "{steps:?}");
    }
    assert!(ql["backtest"]["ticks"].as_u64().unwrap() >= 1_000);
    let bad = h.command(Command::QuickLab(aegis_core::studio::QuickLabRequest { id: None, params: Some(json!({ "name": "vide" })), base: None, symbol: SIM_SYMBOL.into(), hours: 0, data_origin: "synthetic".into() })).await;
    assert!(bad.is_err_and(|e| e.contains("validation technique")));

    // 3. the assistant reads the real state and only proposes
    let a = must(&h, Command::Assistant { message: "quelles positions sont ouvertes ?".into() }).await;
    assert!(a.contains("Aucune position"), "{a}");
    let a = must(&h, Command::Assistant { message: "pourquoi V6 attend ?".into() }).await;
    assert!(a.contains("dernier état"), "{a}");
    // The four example requests of the directive.
    let a = must(&h, Command::Assistant { message: "Montre-moi pourquoi la V2 n'a pas pris de position.".into() }).await;
    assert!(a.contains("n'est pas lancée"), "{a}");
    must(&h, Command::Assistant { message: "Configure un objectif journalier de 5 unités de la devise du compte.".into() }).await;
    let v = h.snapshot();
    let act = v.assistant.pending.first().expect("a proposal, nothing applied yet").clone();
    assert!(!v.objectives.objectives.enabled);
    must(&h, Command::AssistantConfirm { action_id: act.action_id }).await;
    let v = h.snapshot();
    assert!(v.objectives.objectives.enabled && v.objectives.objectives.daily.as_ref().unwrap().value == 5.0);
    let a = must(&h, Command::Assistant { message: "Compare les résultats de V1 et V2 sur la dernière période testée.".into() }).await;
    assert!(a.contains("Comparaison") && a.contains("V1") && a.contains("V2"), "{a}");
    must(&h, Command::Assistant { message: "Crée une stratégie basée sur le momentum des ticks et teste-la sur les données disponibles.".into() }).await;
    let act = h.snapshot().assistant.pending.first().unwrap().clone();
    assert!(act.summary.contains("Quick Lab"), "{}", act.summary);
    let done = must(&h, Command::AssistantConfirm { action_id: act.action_id }).await;
    assert!(done.contains("Quick Lab lancé"), "{done}");
    assert_eq!(h.snapshot().studio.definitions.iter().filter(|d| d.kind == "rules").count(), 1);
    wait_for(&h, "assistant's Quick Lab finished", |v| !v.studio.quicklab_running && v.studio.quicklab.as_ref().is_some_and(|q| q["id"].as_str().is_some_and(|i| i.starts_with("custom_")) && !q["backtest"].is_null())).await;
    // Modify a strategy (new version, proposed) and explain the risk limits.
    must(&h, Command::Assistant { message: "modifie V2 : cible 12 points, stop 18 points".into() }).await;
    let act = h.snapshot().assistant.pending.first().unwrap().clone();
    must(&h, Command::AssistantConfirm { action_id: act.action_id }).await;
    let v2 = h.snapshot().studio.definitions.iter().find(|d| d.id == aegis_tick::named::V2).unwrap().clone();
    assert_eq!((v2.version, v2.params["exits"]["tp_min_points"].as_f64(), v2.params["exits"]["sl_min_points"].as_f64()), (2, Some(12.0), Some(18.0)));
    let a = must(&h, Command::Assistant { message: "explique les limites de risque".into() }).await;
    assert!(a.contains("ne garantit pas un plafond exact"), "{a}");
    let a = must(&h, Command::Assistant { message: "que se passe-t-il sur le marché ?".into() }).await;
    assert!(a.contains("pts/s"), "{a}");
    // The assistant can never obtain an autonomy grant: a DEMO launch from MONITOR is refused.
    must(&h, Command::Assistant { message: format!("lance V2 en démo sur {SIM_SYMBOL}") }).await;
    let act = h.snapshot().assistant.pending.first().unwrap().clone();
    let r = h.command(Command::AssistantConfirm { action_id: act.action_id }).await;
    assert!(r.is_err_and(|e| e.contains("autorisation DÉMO")));
    assert_eq!(h.snapshot().mode, Mode::Monitor);
    let a = must(&h, Command::Assistant { message: format!("lance V2 en réel sur {SIM_SYMBOL}") }).await;
    assert!(a.contains("jamais"), "{a}");

    // 4. profiles: demo / real kept apart, backup before applying, restore
    let r = h.command(Command::ProfileApply { name: "Prudent (réel)".into() }).await;
    assert!(r.is_err_and(|e| e.contains("RÉEL")));
    let before = h.snapshot().risk_config.risk_per_trade_pct;
    must(&h, Command::ProfileApply { name: "Prudent (démo)".into() }).await;
    let v = h.snapshot();
    assert_eq!(v.risk_config.risk_per_trade_pct, 0.25);
    let backup = v.profiles.history.iter().find(|c| c.what.contains("Prudent (démo)")).and_then(|c| c.backup_id.clone()).expect("backup recorded");
    must(&h, Command::RestoreSettings { backup_id: backup }).await;
    assert_eq!(h.snapshot().risk_config.risk_per_trade_pct, before);
    must(&h, Command::ProfileSave { name: "Mon réglage".into(), kind: aegis_core::profiles::ProfileKind::Personnalise, account: aegis_core::profiles::AccountScope::Demo, note: String::new() }).await;
    let export: serde_json::Value = serde_json::from_str(&must(&h, Command::ProfileExport { name: "Mon réglage".into() }).await).unwrap();
    must(&h, Command::ProfileImport { data: export }).await;
    let cmp: serde_json::Value = serde_json::from_str(&must(&h, Command::ProfileCompare { a: "Mon réglage".into(), b: "Mon réglage (importé)".into() }).await).unwrap();
    assert!(cmp["differences"].as_array().unwrap().is_empty());
    assert!(h.command(Command::ProfileDelete { name: "Équilibré (démo)".into() }).await.is_err(), "built-in profiles stay");
    assert_eq!(h.snapshot().profiles.ui_prefs["theme"], "aurora", "AURORA is the main theme");
    must(&h, Command::SetUiPrefs { prefs: json!({ "theme": "obsidian" }) }).await;
    assert!(h.command(Command::SetUiPrefs { prefs: json!({ "theme": "rose" }) }).await.is_err());

    // 5. strategy versions, export / import, rollback
    let v = h.snapshot();
    let id = v.studio.definitions.iter().find(|d| d.kind == "rules").unwrap().id.clone();
    let mut p = v.studio.definitions.iter().find(|d| d.id == id).unwrap().params.clone();
    p["exits"]["tp_min_points"] = json!(12.0);
    must(&h, Command::StrategySave { id: Some(id.clone()), name: None, base: None, params: p, note: "cible 12".into() }).await;
    must(&h, Command::StrategyRollback { id: id.clone(), version: 1 }).await;
    let d = h.snapshot().studio.definitions.iter().find(|d| d.id == id).unwrap().clone();
    assert_eq!(d.version, 3, "a rollback is a new version");
    assert_eq!(d.params, d.history[0].params);
    let doc: serde_json::Value = serde_json::from_str(&must(&h, Command::StrategyExport { id: id.clone() }).await).unwrap();
    must(&h, Command::StrategyImport { data: doc }).await;
    must(&h, Command::StrategyDuplicate { id: aegis_tick::named::V2.into(), name: Some("V2 lente".into()) }).await;
    assert_eq!(h.snapshot().studio.definitions.iter().filter(|d| d.kind == "variant").count(), 1);

    // 6. restart: definitions, launches, profiles, objectives, history and preferences are kept
    sim.stop().await;
    h.shutdown().await;
    let h = start(cfg.clone()).await.unwrap();
    let v = h.snapshot();
    assert_eq!(v.studio.definitions.iter().filter(|d| d.kind == "rules").count(), 2);
    assert!(v.studio.launches.iter().any(|l| l.active && l.strategy_id == aegis_tick::named::V6));
    assert!(v.profiles.profiles.iter().any(|p| p.name == "Mon réglage (importé)"));
    assert_eq!(v.profiles.ui_prefs["theme"], "obsidian");
    assert!(v.objectives.objectives.enabled);
    assert!(v.profiles.history.len() >= 5);
    h.shutdown().await;
}
