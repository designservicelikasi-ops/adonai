//! AEGIS V1 (phase 3) end to end: the real engine, the real protocol over TCP and the simulated
//! terminal (TEST ADAPTER, accelerated market clock). Proves the engine's V1 logic in
//! observation: decisions are explained, NO order is sent. This is NOT a connection to a real
//! MetaTrader 5.

use aegis_core::view::EngineView;
use aegis_core::{resolve_shared_key, start, Command, EngineConfig, EngineHandle};
use aegis_simterminal::{spawn, PriceFeed, SimTerminalConfig, SIM_SYMBOL};
use aegis_types::*;
use aegis_v1::{V1Mode, V1Settings, Verdict};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("aegis-v1-e2e-{name}-{}", new_id("t")));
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

/// Price always rising: M1 and M2 green at every window → BUY each minute.
fn sim(h: &EngineHandle, cfg: &EngineConfig) -> SimTerminalConfig {
    let (psk, _) = resolve_shared_key(cfg).unwrap();
    let mut s = SimTerminalConfig::new(&h.bridge_addr.to_string(), &psk);
    s.feed = PriceFeed::Script((0..4_000).map(|i| 1.1000 + i as f64 * 0.00001).collect());
    // One tick every 2 s of market time, 50 ticks per real second: one market minute ≈ 0.6 s.
    s.sim_ms_per_tick = 2_000;
    s.tick_interval_ms = 20;
    s
}

async fn wait_for(h: &EngineHandle, what: &str, f: impl Fn(&EngineView) -> bool) -> Arc<EngineView> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let v = h.snapshot();
        if f(&v) {
            return v;
        }
        if tokio::time::Instant::now() > deadline {
            let logs: Vec<String> = v.logs.iter().take(30).map(|l| format!("[{}] {}", l.source, l.text)).collect();
            panic!("timeout waiting for: {what}\nv1: {:#?}\nrecent engine log:\n{}", v.v1.counts, logs.join("\n"));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v1_observes_live_ticks_explains_each_minute_and_sends_no_order() {
    let dir = temp_dir("observe");
    // Settings saved before the start are read at start-up.
    let saved = V1Settings { symbol: SIM_SYMBOL.into(), window_s: 5, ..Default::default() };
    saved.save(&dir).unwrap();
    let cfg = config(&dir);
    let h = start(cfg.clone()).await.unwrap();
    assert_eq!(h.snapshot().v1.settings, saved);
    assert!(h.snapshot().v1.error.is_none());

    let t = spawn(sim(&h, &cfg));
    let v = wait_for(&h, "V1 would enter", |v| v.v1.counts.would_enter >= 3).await;
    let d = &v.v1.decisions;
    // Each minute evaluated once, at the end of its 5 s window, read at or before it.
    let mut minutes = HashSet::new();
    for x in d {
        let ev = x.evaluation.as_ref().unwrap();
        assert!(minutes.insert(ev.m1_open_ts), "minute évaluée deux fois : {}", ev.m1_open_ts);
        assert_eq!(ev.expiry_ts, ev.m1_open_ts + 5_000);
        assert!(ev.decided_ts > ev.expiry_ts);
        if let Some(m1) = &ev.m1 {
            assert!(m1.price_ts <= ev.expiry_ts);
            assert_eq!(m1.elapsed_ms, 5_000);
        }
    }
    // The first minutes after the connection have an unknown opening: no signal, explained.
    let first = d.last().unwrap();
    assert_ne!(first.decision.as_ref().unwrap().verdict, Verdict::Enter, "{first:#?}");
    // Rising price: green + green = BUY, recorded as « entrerait », never sent.
    let enter: Vec<_> = d.iter().filter(|x| x.decision.as_ref().unwrap().verdict == Verdict::Enter).collect();
    assert!(enter.len() >= 3);
    for x in &enter {
        let dec = x.decision.as_ref().unwrap();
        assert_eq!(dec.side, Some(Side::Buy));
        assert!(dec.cid.as_ref().unwrap().starts_with("v1-EURUSD.sim-"));
        assert!(x.action.contains("aucun ordre envoyé"), "{}", x.action);
    }
    assert!(v.v1.execution.contains("AUCUN ordre"));
    assert!(v.positions.is_empty(), "aucune position ne doit être ouverte");
    assert!(v.v1.positions.is_empty());
    assert!(v.v1.live.is_some());
    assert_eq!(v.mode, Mode::Monitor);

    // JSON form used by the HTTP API.
    let json = serde_json::to_value(Command::V1SetSettings(saved.clone())).unwrap();
    assert_eq!(json["type"], "v1_set_settings");
    let back: Command = serde_json::from_str(r#"{"type":"v1_set_settings","args":{"symbol":"EURUSD.sim","window_s":5}}"#).unwrap();
    assert!(matches!(back, Command::V1SetSettings(ref x) if x.window_s == 5 && x.max_positions == 5));

    // Settings: an invalid value is refused; DÉMO is accepted on the simulator but nothing is
    // sent while the engine is in MONITOR (it says why); a valid change is saved to the file.
    let e = h.command(Command::V1SetSettings(V1Settings { window_s: 7, ..saved.clone() })).await.unwrap_err();
    assert!(e.contains("5 ou 10"), "{e}");
    let r = h.command(Command::V1SetSettings(V1Settings { mode: V1Mode::Demo, ..saved.clone() })).await.unwrap();
    assert!(r.contains("aucun ordre ne partira") && r.contains("MONITOR"), "{r}");
    let v = wait_for(&h, "entry not sent in MONITOR", |v| v.v1.decisions.iter().any(|d| d.action.contains("NON envoyée"))).await;
    assert!(v.positions.is_empty() && v.orders.is_empty());
    let e = h.command(Command::V1SetSettings(V1Settings { mode: V1Mode::Real, ..saved.clone() })).await.unwrap_err();
    assert!(e.contains("RÉEL verrouillé"), "{e}");
    let changed = V1Settings { window_s: 10, tp_points: 150.0, ..saved.clone() }; // back to BACKTEST
    h.command(Command::V1SetSettings(changed.clone())).await.unwrap();
    assert_eq!(V1Settings::load(&dir).unwrap(), Some(changed.clone()));
    let v = wait_for(&h, "window of 10 s used", |v| v.v1.decisions.first().is_some_and(|x| x.evaluation.as_ref().unwrap().expiry_ts - x.evaluation.as_ref().unwrap().m1_open_ts == 10_000)).await;
    let last_evaluated = v.v1.last_evaluated_m1;
    assert!(last_evaluated.is_some());
    let _ = t.stop().await;
    h.shutdown().await;

    // Restart: settings and the last minute evaluated are read back.
    let h = start(cfg.clone()).await.unwrap();
    let v = h.snapshot();
    assert_eq!(v.v1.settings, changed);
    assert!(v.v1.last_evaluated_m1 >= last_evaluated);
    h.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_settings_file_stops_v1_without_being_overwritten() {
    let dir = temp_dir("broken");
    std::fs::write(V1Settings::path(&dir), r#"{"window_s": 30}"#).unwrap();
    let cfg = config(&dir);
    let h = start(cfg.clone()).await.unwrap();
    let v = h.snapshot();
    let e = v.v1.error.clone().expect("erreur signalée");
    assert!(e.contains("5 ou 10"), "{e}");
    assert!(v.logs.iter().any(|l| l.source == "v1" && l.text.contains("arrêtée")));
    assert_eq!(std::fs::read_to_string(V1Settings::path(&dir)).unwrap(), r#"{"window_s": 30}"#);
    // Valid settings sent by the user repair it.
    h.command(Command::V1SetSettings(V1Settings::default())).await.unwrap();
    assert!(h.snapshot().v1.error.is_none() || wait_for(&h, "error cleared", |v| v.v1.error.is_none()).await.v1.error.is_none());
    h.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v1_backtest_replays_the_archived_ticks_with_the_live_code() {
    let dir = temp_dir("backtest");
    V1Settings { symbol: SIM_SYMBOL.into(), ..Default::default() }.save(&dir).unwrap();
    let cfg = config(&dir);
    let h = start(cfg.clone()).await.unwrap();
    // No tick archived yet: a clear refusal or « données insuffisantes », never invented data.
    let e = h.command(Command::V1Backtest(Default::default())).await.unwrap_err();
    assert!(e.contains("fiche de l'instrument") || e.contains("période"), "{e}");

    let mut s = sim(&h, &cfg);
    s.sim_ms_per_tick = 5_000; // 12 ticks per market minute
    s.tick_interval_ms = 10;
    let t = spawn(s);
    // ≈ 2 h of market time.
    wait_for(&h, "1 500 live ticks", |v| v.tick.totals.accepted >= 1_500).await;
    let _ = t.stop().await;
    h.command(Command::TickLab { action: "flush".into() }).await.unwrap();
    wait_for(&h, "ticks archived", |v| v.tick.lab.stats.ticks >= 1_500).await;

    let req = aegis_core::v1::V1BacktestRequest { from_ms: 1, to_ms: i64::MAX / 4, ..Default::default() };
    let msg = h.command(Command::V1Backtest(req.clone())).await.unwrap();
    assert!(msg.contains("backtest V1 terminé"), "{msg}");
    let v = h.snapshot();
    let r = v.v1.backtest.clone().expect("rapport dans la vue");
    assert!(!v.v1.backtest_running);
    assert!(r.ticks >= 1_500, "{}", r.ticks);
    assert!(r.data_notes.iter().any(|n| n.contains("SIMULÉES")), "{:?}", r.data_notes);
    // Rising script: BUY signals only, entries closed by their take-profit or still open.
    assert!(r.counts.entries > 0, "{:?}", r.counts);
    assert_eq!(r.counts.sell_signals, 0);
    assert_eq!(r.take_profits + r.still_open, r.counts.entries);
    assert!(r.max_open_positions <= 5);
    assert_eq!(r.settings.symbol, SIM_SYMBOL);
    // The full report is saved, the engine sent nothing.
    let saved: aegis_v1::backtest::BacktestReport = serde_json::from_slice(&std::fs::read(dir.join("v1-backtest-last.json")).unwrap()).unwrap();
    assert_eq!(saved.counts, r.counts);
    assert!(v.positions.is_empty());
    assert_eq!(v.mode, Mode::Monitor);
    // Same archive, same settings: same result.
    h.command(Command::V1Backtest(req)).await.unwrap();
    assert_eq!(h.snapshot().v1.backtest.as_ref().unwrap().counts, r.counts);
    h.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
