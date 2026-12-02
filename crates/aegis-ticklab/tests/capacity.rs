//! Capacity measurement (run with `cargo test --release -p aegis-ticklab --test capacity -- --ignored --nocapture`).
//! Synthetic ticks: measures the software, not a market.
use aegis_tick::features::{FeatureConfig, TickWindows};
use aegis_tick::fusion::{decide, FusionConfig, MarketContext};
use aegis_tick::learn::{Experience, LearnConfig, Registry};
use aegis_tick::strategies::{default_tick_strategies, TickStrategy};
use aegis_tick::RichTick;
use aegis_types::Side;
use std::time::Instant;

fn ticks(n: usize) -> Vec<RichTick> {
    let mut seed = 7u64;
    let mut mid = 110_000.0;
    let mut ts = 1_790_000_000_000i64;
    (0..n)
        .map(|i| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let r = ((seed >> 33) as f64 / (1u64 << 31) as f64) - 0.5;
            mid += if (i / 500) % 2 == 0 { 0.3 + r } else { 2.0 * r };
            ts += 20 + ((seed >> 20) % 200) as i64;
            let bid = (mid - 1.0) * 0.00001;
            RichTick::basic(ts, bid, bid + 0.00002)
        })
        .collect()
}

#[test]
#[ignore]
fn capacity() {
    let n = 200_000;
    let t = ticks(n);
    let all = default_tick_strategies();
    let refs: Vec<(&dyn TickStrategy, f64)> = all.iter().map(|s| (s.as_ref(), 1.0)).collect();
    let mut ws = TickWindows::new(FeatureConfig::default(), 0.00001);
    let ctx = MarketContext::default();
    let mut lat = Vec::with_capacity(n);
    let (mut buys, mut sells) = (0, 0);
    let start = Instant::now();
    for x in &t {
        let s = Instant::now();
        ws.push(x);
        let f = ws.features().unwrap();
        let d = decide("EURUSD", &f, &ctx, &refs, &FusionConfig::default());
        match d.action {
            aegis_tick::DecisionAction::Buy => buys += 1,
            aegis_tick::DecisionAction::Sell => sells += 1,
            _ => {}
        }
        lat.push(s.elapsed().as_nanos() as u64);
    }
    let total = start.elapsed();
    lat.sort_unstable();
    let p = |q: f64| lat[((lat.len() as f64 - 1.0) * q) as usize] as f64 / 1000.0;
    eprintln!("TICK ANALYSIS: {n} ticks in {:.2} s = {:.0} ticks/s; per tick median {:.1} µs, p99 {:.1} µs, max {:.1} µs ({} BUY, {} SELL)", total.as_secs_f64(), n as f64 / total.as_secs_f64(), p(0.5), p(0.99), p(1.0), buys, sells);

    let mut r = Registry::new(LearnConfig::default(), 0);
    let mut seed = 3u64;
    let m = 20_000;
    let s = Instant::now();
    for i in 0..m {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let x0 = (seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
        let mut features = vec![0.0; 40];
        features[0] = x0;
        r.learn(Experience { id: format!("e{i}"), ts_ms: i as i64, symbol: "X".into(), strategy_id: "tick_momentum".into(), side: Side::Buy, origin: "bench".into(), features, context_alignment: 0.0, news_state: String::new(), expected_net: 0.0, net: if x0 > 0.0 { 1.0 } else { -1.0 }, gross: 0.0, costs: 0.0, slippage_points: 0.0, mfe_points: 0.0, mae_points: 0.0, hold_ms: 0, exit_reason: String::new() });
    }
    let e = s.elapsed();
    eprintln!("LEARNING: {m} experiences in {:.2} s (incl. {} batch refits, last {:.1} ms); mean update {:.1} µs; {}", e.as_secs_f64(), r.stats.refits, r.stats.refit_ms_last, r.stats.update_us_mean, r.validation_status());

    let dir = std::env::temp_dir().join(format!("aegis-cap-{}", std::process::id()));
    let mut lab = aegis_ticklab::TickLab::open(&dir).unwrap();
    let s = Instant::now();
    for chunk in t.chunks(5_000) {
        lab.write_batch("EURUSD", 0.00001, chunk, 0).unwrap();
    }
    let w = s.elapsed();
    let st = lab.stats();
    let s = Instant::now();
    let back = lab.read_range("EURUSD", 0, i64::MAX).unwrap();
    let rd = s.elapsed();
    eprintln!("ARCHIVE: wrote+verified {n} ticks in {:.2} s ({:.0} ticks/s), raw {} KB → {} KB (×{:.1}), read back {} ticks in {:.2} s", w.as_secs_f64(), n as f64 / w.as_secs_f64(), st.raw_bytes / 1024, st.compressed_bytes / 1024, st.compression_ratio, back.len(), rd.as_secs_f64());
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(back.len(), n);
}
