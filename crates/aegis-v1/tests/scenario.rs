//! One hour of ticks through the whole V1 logic (signal → decision → account), with a restart
//! in the middle that replays ticks already seen. The "account" here is a test double that
//! opens a position on each `Enter` and never reaches the take-profit: it is NOT MetaTrader 5.

use aegis_types::Side;
use aegis_v1::*;
use std::collections::HashSet;

const T0: i64 = 1_765_000_800_000; // even minute
const S: i64 = 1_000;

/// A tick every 2 s, price always rising: M1 and M2 are green at every window.
fn tick(i: i64) -> (i64, f64) {
    (T0 + i * 2 * S, 1.1000 + i as f64 * 0.00001)
}

struct Account {
    positions: Vec<V1Position>,
    cids: Vec<String>,
}

fn run(range: std::ops::Range<i64>, sig: &mut SignalEngine, st: &mut V1State, acc: &mut Account, s: &V1Settings, log: &mut Vec<Decision>) {
    for i in range {
        let (ts, bid) = tick(i);
        for ev in sig.on_tick(ts, bid) {
            st.last_evaluated_m1 = Some(ev.m1_open_ts);
            let f = Facts {
                connected: true,
                trade_allowed: true,
                positions: acc.positions.clone(),
                spread_points: Some(10.0),
                day_net: Some(0.0),
                last_entry_ts: st.last_entry_ts,
                ..Default::default()
            };
            let d = decide(s, &ev, &f);
            if d.verdict == Verdict::Enter {
                let cid = d.cid.clone().unwrap();
                acc.cids.push(cid.clone());
                acc.positions.push(V1Position { ticket: acc.positions.len() as i64 + 1, side: d.side.unwrap(), volume: d.volume, open_ts: ts + 300 });
                st.last_entry_ts = Some(ts);
                st.last_entry_cid = Some(cid);
            }
            log.push(d);
        }
    }
}

#[test]
fn one_hour_entries_every_ten_minutes_up_to_five_without_duplicates_across_a_restart() {
    let dir = std::env::temp_dir().join(format!("aegis-v1-scenario-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s = V1Settings { max_total_volume: 1.0, ..Default::default() };
    let mut acc = Account { positions: Vec::new(), cids: Vec::new() };
    let mut log = Vec::new();

    let mut st = V1State::load(&dir, &s.symbol).unwrap();
    let mut sig = SignalEngine::new(s.window_ms(), s.max_tick_gap_s as i64 * S, st.last_evaluated_m1);
    // 0 → 25 min 30 s, then the engine stops.
    run(0..765, &mut sig, &mut st, &mut acc, &s, &mut log);
    st.save(&dir).unwrap();

    // Restart: state read back, the terminal replays the last two minutes of ticks.
    let mut st = V1State::load(&dir, &s.symbol).unwrap();
    let mut sig = SignalEngine::new(s.window_ms(), s.max_tick_gap_s as i64 * S, st.last_evaluated_m1);
    run(705..1_800, &mut sig, &mut st, &mut acc, &s, &mut log);

    let minutes: Vec<i64> = acc.positions.iter().map(|p| (p.open_ts - T0) / 60_000).collect();
    assert_eq!(minutes, vec![0, 10, 20, 30, 40], "entrées aux minutes {minutes:?}");
    assert!(acc.positions.iter().all(|p| p.side == Side::Buy));
    let unique: HashSet<&String> = acc.cids.iter().collect();
    assert_eq!(unique.len(), acc.cids.len(), "ordre en double : {:?}", acc.cids);
    // Each minute decided at most once, even with the replayed ticks.
    let mut seen = HashSet::new();
    assert!(log.iter().all(|d| seen.insert(d.m1_open_ts)), "minute évaluée deux fois");
    // Between the entries: waits; after the 5th: blocked by the maximum.
    assert!(log.iter().filter(|d| d.verdict == Verdict::Wait).count() >= 35);
    let blocked: Vec<&Decision> = log.iter().filter(|d| d.verdict == Verdict::Blocked).collect();
    assert!(!blocked.is_empty());
    assert!(blocked.iter().all(|d| d.m1_open_ts >= T0 + 50 * 60_000 && d.reasons.iter().any(|r| r.contains("maximum 5"))), "{blocked:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
