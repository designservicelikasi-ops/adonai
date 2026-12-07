//! AEGIS V1 — automatic data collection at the first connection, end to end: the real engine,
//! the real protocol over TCP and the simulated terminal (TEST ADAPTER) holding a tick history.
//! These tests prove the engine's logic; they are NOT a connection to a real MetaTrader 5.

use aegis_core::collect::Phase;
use aegis_core::view::EngineView;
use aegis_core::{resolve_shared_key, start, Command, EngineConfig, EngineHandle};
use aegis_simterminal::{spawn, PriceFeed, SimControl, SimTerminalConfig, SIM_SYMBOL};
use aegis_types::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("aegis-collect-{name}-{}", new_id("t")));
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
    cfg.collect.history_hours = 2;
    cfg.collect.chunk_minutes = 30;
    cfg
}

/// The terminal's tick history: one tick every 2 s from 90 to 30 minutes ago, except a
/// 10-minute silence (70 → 60 min ago) where the broker has nothing.
fn archive(now: i64) -> Vec<(i64, f64, f64)> {
    let mut v = Vec::new();
    let mut t = now - 90 * 60_000;
    let mut i = 0u64;
    while t < now - 30 * 60_000 {
        if !(t >= now - 70 * 60_000 && t < now - 60 * 60_000) {
            let bid = 1.1000 + ((i * 7) % 11) as f64 * 0.00001;
            v.push((t, bid, bid + 0.0001));
            i += 1;
        }
        t += 2_000;
    }
    v
}

fn sim(h: &EngineHandle, cfg: &EngineConfig, ticks: Vec<(i64, f64, f64)>, modern: bool) -> SimTerminalConfig {
    let (psk, _) = resolve_shared_key(cfg).unwrap();
    let mut s = SimTerminalConfig::new(&h.bridge_addr.to_string(), &psk);
    s.feed = PriceFeed::Script(vec![1.1000, 1.1001]);
    // No live tick: what the archive holds can only come from the history collection.
    s.start_paused = true;
    s.tick_archive = ticks;
    s.history_protocol = modern;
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
            panic!("timeout waiting for: {what}\ncollect: {:#?}\nrecent engine log:\n{}", v.collect, logs.join("\n"));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn phase(v: &EngineView) -> Option<Phase> {
    v.collect.symbols.iter().find(|s| s.symbol == SIM_SYMBOL).map(|s| s.phase)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_connection_collects_the_history_once_without_touching_live_analysis() {
    let dir = temp_dir("first");
    let cfg = config(&dir);
    let h = start(cfg.clone()).await.unwrap();
    let ticks = archive(now_ms());
    let expected = ticks.len() as u64;
    assert_eq!(expected, 1_500);

    let first = spawn(sim(&h, &cfg, ticks.clone(), true));
    let v = wait_for(&h, "history collected", |v| phase(v) == Some(Phase::Done)).await;
    let s = v.collect.symbols.iter().find(|s| s.symbol == SIM_SYMBOL).unwrap();
    // Empty archive: the whole window (2 h) is missing, asked in 4 requests of 30 min.
    assert_eq!(s.planned_ranges, 4, "{s:#?}");
    assert_eq!(s.done_ranges, 4);
    assert!(s.failed.is_empty(), "{:?}", s.failed);
    // 120 → 90 min ago: the terminal has no tick there; an answer, not a hole.
    assert!(s.empty_ranges >= 1);
    assert_eq!(s.ticks_received, expected);
    assert_eq!(s.ticks_stored, expected);
    assert_eq!(s.ticks_already_archived, 0);
    // History never reached the live pipeline (sequencer, candles in progress, strategies).
    assert_eq!(v.tick.totals.accepted, 0);
    assert!(v.tick.symbols.iter().all(|x| x.symbol != SIM_SYMBOL || x.stats.accepted == 0));
    // The archive holds exactly the terminal's ticks.
    let v = wait_for(&h, "archive stats", |v| v.tick.lab.stats.ticks == expected).await;
    assert_eq!(v.tick.lab.stats.symbols.get(SIM_SYMBOL).map(|x| x.0), Some(expected));
    // Coverage: nothing left to ask for in the window.
    let v = wait_for(&h, "coverage refreshed", |v| v.collect.symbols.iter().any(|s| s.coverage.as_ref().is_some_and(|c| c.batch_ticks == expected))).await;
    let c = v.collect.symbols[0].coverage.clone().unwrap();
    assert!(c.missing.is_empty(), "missing: {:?}", c.missing);
    assert!(!c.empty.is_empty(), "the empty range is reported as such");
    assert_eq!(c.duplicates, 0, "nothing archived twice");
    // M1 / M2 candle coverage is reported (none built: no live tick, no candle history here).
    let names: Vec<&str> = v.collect.symbols[0].candles.iter().map(|c| c.timeframe.as_str()).collect();
    assert_eq!(names, vec!["M1", "M2"]);

    // Reconnection (internet cut, MT5 restarted...): the archive is re-read, nothing already
    // held is asked for again, nothing is written twice.
    first.control.send(SimControl::Disconnect).await.unwrap();
    let _ = first.task.await;
    wait_for(&h, "disconnection seen", |v| v.connection.is_none()).await;
    let second = spawn(sim(&h, &cfg, ticks, true));
    let v = wait_for(&h, "second plan", |v| v.bridge.connections_accepted == 2 && phase(v) == Some(Phase::Done)).await;
    let s = v.collect.symbols.iter().find(|s| s.symbol == SIM_SYMBOL).unwrap();
    assert_eq!(s.planned_ranges, 0, "everything is already covered: {s:#?}");
    assert_eq!(v.tick.lab.stats.ticks, expected, "no duplicate written");
    let v = wait_for(&h, "coverage after reconnection", |v| v.collect.symbols[0].coverage.as_ref().is_some_and(|c| c.to > c.from)).await;
    assert_eq!(v.collect.symbols[0].coverage.as_ref().unwrap().duplicates, 0);

    // A manual request for a longer window asks only for what is not covered.
    let msg = h.command(Command::CollectHistory { symbol: SIM_SYMBOL.into(), hours: 3 }).await.unwrap();
    assert!(msg.contains("lancée"), "{msg}");
    let v = wait_for(&h, "manual collection", |v| {
        v.collect.symbols.iter().any(|s| s.symbol == SIM_SYMBOL && s.phase == Phase::Done && s.window_to - s.window_from > 2 * 3_600_000)
    })
    .await;
    let s = v.collect.symbols.iter().find(|s| s.symbol == SIM_SYMBOL).unwrap();
    assert_eq!(s.planned_ranges, 2, "only the extra hour (3 h ago → 2 h ago), in 2 requests: {s:#?}");
    assert_eq!(s.ticks_stored, 0);
    assert_eq!(v.tick.lab.stats.ticks, expected);
    let _ = second.stop().await;
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_old_connector_gets_no_history_collection_and_the_reason_is_shown() {
    let dir = temp_dir("old");
    let cfg = config(&dir);
    let h = start(cfg.clone()).await.unwrap();
    let s = spawn(sim(&h, &cfg, archive(now_ms()), false));
    let v = wait_for(&h, "unsupported", |v| phase(v) == Some(Phase::Unsupported)).await;
    let x = v.collect.symbols.iter().find(|x| x.symbol == SIM_SYMBOL).unwrap();
    assert!(x.reason.as_deref().unwrap_or("").contains("1.33"), "{:?}", x.reason);
    assert_eq!(x.planned_ranges, 0);
    let err = h.command(Command::CollectHistory { symbol: SIM_SYMBOL.into(), hours: 2 }).await.unwrap_err();
    assert!(err.contains("1.33"), "{err}");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(h.snapshot().tick.lab.stats.ticks, 0, "nothing requested, nothing archived");
    let _ = s.stop().await;
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn collection_can_be_switched_off() {
    let dir = temp_dir("off");
    let mut cfg = config(&dir);
    cfg.collect.enabled = false;
    let h = start(cfg.clone()).await.unwrap();
    let s = spawn(sim(&h, &cfg, archive(now_ms()), true));
    let v = wait_for(&h, "unsupported", |v| phase(v) == Some(Phase::Unsupported)).await;
    assert!(v.collect.symbols[0].reason.as_deref().unwrap_or("").contains("désactivée"));
    let _ = s.stop().await;
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hole_in_the_live_stream_is_filled_by_the_collector_not_analysed_live() {
    let dir = temp_dir("hole");
    let mut cfg = config(&dir);
    cfg.ticklab.batch_ticks = 500;
    let h = start(cfg.clone()).await.unwrap();
    let mut s = sim(&h, &cfg, Vec::new(), true);
    s.feed = PriceFeed::Synthetic { seed: 5 };
    s.start_paused = false;
    s.tick_interval_ms = 2;
    s.sim_ms_per_tick = 100;
    let sim = spawn(s);
    wait_for(&h, "live ticks", |v| v.tick.symbols.iter().any(|x| x.symbol == SIM_SYMBOL && x.stats.accepted > 200) && phase(v) == Some(Phase::Done)).await;
    let before = h.snapshot().tick.totals.accepted;
    // 25 frames lost on the way: the hole is seen by the numbering and handed to the collector.
    sim.control.send(SimControl::DropTicks(25)).await.unwrap();
    let v = wait_for(&h, "hole filled by the collector", |v| {
        v.collect.symbols.iter().any(|x| x.symbol == SIM_SYMBOL && x.recovery_ranges >= 1 && x.phase == Phase::Done && x.ticks_received >= 25)
            && v.tick.symbols.iter().any(|x| x.symbol == SIM_SYMBOL && x.stats.missing_by_seq >= 25)
    })
    .await;
    assert!(v.logs.iter().any(|l| l.source == "tick" && l.text.contains("confiée à la collecte")));
    let t = v.tick.symbols.iter().find(|x| x.symbol == SIM_SYMBOL).unwrap();
    assert_eq!(t.stats.recovered, 0, "the old recovery path is not used with connector 1.33");
    let x = v.collect.symbols.iter().find(|x| x.symbol == SIM_SYMBOL).unwrap();
    assert!(x.failed.is_empty(), "{:?}", x.failed);
    // The recovered ticks are past data: archived, never counted as live.
    assert!(v.tick.totals.accepted >= before);
    assert_eq!(v.tick.totals.history_ignored, 0);
    let _ = sim.stop().await;
    h.shutdown().await;
}

