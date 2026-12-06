//! Multi-window tick microstructure features.
//!
//! All distances are in **points** (price / `point`), all speeds per second, so the
//! same thresholds mean the same thing on every instrument. Windows end at the last
//! accepted tick. When a window holds too few ticks it is widened (adaptive mode, up
//! to `adaptive_max_factor`) and the effective width is reported.

use crate::{RichTick, TickQuality};
use aegis_types::TimestampMs;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FeatureConfig {
    /// Window widths in ms (sorted, 50..=120000).
    pub windows_ms: Vec<i64>,
    /// Widen a window that holds fewer than `min_ticks` ticks.
    pub adaptive: bool,
    pub min_ticks: usize,
    pub adaptive_max_factor: f64,
    /// Hard cap of ticks kept in memory per symbol.
    pub max_ticks: usize,
}

impl Default for FeatureConfig {
    fn default() -> Self {
        FeatureConfig { windows_ms: vec![100, 250, 500, 1_000, 2_000, 3_000, 5_000, 10_000], adaptive: true, min_ticks: 4, adaptive_max_factor: 4.0, max_ticks: 20_000 }
    }
}

impl FeatureConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.windows_ms.is_empty() || self.windows_ms.len() > 16 {
            return Err("tick.features.windows_ms must hold 1..16 windows".into());
        }
        if self.windows_ms.iter().any(|w| !(50..=120_000).contains(w)) || self.windows_ms.windows(2).any(|p| p[0] >= p[1]) {
            return Err("tick.features.windows_ms must be strictly increasing, within 50..120000 ms".into());
        }
        if !(2..=1_000).contains(&self.min_ticks) {
            return Err("tick.features.min_ticks must be within 2..1000".into());
        }
        if !(self.adaptive_max_factor.is_finite() && (1.0..=20.0).contains(&self.adaptive_max_factor)) {
            return Err("tick.features.adaptive_max_factor must be within 1..20".into());
        }
        if !(1_000..=1_000_000).contains(&self.max_ticks) {
            return Err("tick.features.max_ticks must be within 1000..1000000".into());
        }
        Ok(())
    }
    pub fn horizon_ms(&self) -> i64 {
        let w = *self.windows_ms.last().unwrap_or(&10_000) as f64;
        (w * self.adaptive_max_factor.max(1.0)).ceil() as i64 * 2
    }
}

/// Features of one window.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowFeatures {
    pub window_ms: i64,
    /// Width actually used (≥ `window_ms` when widened).
    pub effective_ms: i64,
    pub ticks: usize,
    /// Ticks per second.
    pub frequency: f64,
    /// Last mid − first mid, points.
    pub displacement: f64,
    /// Points per second.
    pub velocity: f64,
    /// Velocity change between the two halves, points/s².
    pub acceleration: f64,
    /// Displacement / (tick volatility × √moves): how directional the move is (dimensionless).
    pub momentum: f64,
    /// (up-ticks − down-ticks) / moves, in [−1, 1].
    pub imbalance: f64,
    /// Standard deviation of tick-to-tick mid changes, points.
    pub micro_volatility: f64,
    /// Share of direction changes between consecutive moves, in [0, 1].
    pub oscillation: f64,
    /// Longest run in one direction / moves, in [0, 1].
    pub persistence: f64,
    /// High − low of the mid, points.
    pub range: f64,
    /// Where the last mid sits in the range: 0 = low, 1 = high.
    pub range_position: f64,
    pub spread_mean: f64,
    pub spread_max: f64,
    /// +1 last mid above the window's earlier high, −1 below its earlier low, 0 otherwise.
    pub breakout: i8,
    /// The window broke its earlier extreme then came back inside (+1 failed up, −1 failed down).
    pub false_breakout: i8,
    /// First and second halves moved in opposite directions, both significantly (+1 turned up, −1 turned down).
    pub reversal: i8,
    pub mean_inter_tick_ms: f64,
}

/// Everything known about the tick stream at one instant.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TickFeatures {
    /// Instrument (set by the engine; empty in pure computations).
    #[serde(default)]
    pub symbol: String,
    pub ts_ms: TimestampMs,
    pub bid: f64,
    pub ask: f64,
    pub spread_points: f64,
    pub windows: Vec<WindowFeatures>,
    /// Ticks/s over the shortest window ≥ 1 s divided by ticks/s over the longest window.
    pub burst: f64,
    /// (spread − mean spread of the longest window) / its standard deviation.
    pub spread_z: f64,
    /// Frequency change between 1 s and 5 s windows (ratio − 1).
    pub speed_change: f64,
    /// Market activity class from tick frequency: "dormant", "calme", "actif", "rafale".
    pub activity: String,
    /// The last tick is suspect or follows a gap: no entry may be triggered on it.
    pub degraded: bool,
    /// Ticks held in memory.
    pub buffered: usize,
}

impl TickFeatures {
    /// The configured window closest to `ms`.
    pub fn w(&self, ms: i64) -> &WindowFeatures {
        static EMPTY: WindowFeatures = WindowFeatures {
            window_ms: 0, effective_ms: 0, ticks: 0, frequency: 0.0, displacement: 0.0, velocity: 0.0, acceleration: 0.0, momentum: 0.0,
            imbalance: 0.0, micro_volatility: 0.0, oscillation: 0.0, persistence: 0.0, range: 0.0, range_position: 0.5, spread_mean: 0.0,
            spread_max: 0.0, breakout: 0, false_breakout: 0, reversal: 0, mean_inter_tick_ms: 0.0,
        };
        self.windows.iter().min_by_key(|w| (w.window_ms - ms).abs()).unwrap_or(&EMPTY)
    }

    /// Fixed-length numeric vector used by the learning models and the experience memory.
    /// Order is stable (see [`TickFeatures::vector_names`]).
    pub fn vector(&self) -> Vec<f64> {
        let mut v = Vec::with_capacity(40);
        for ms in [500, 2_000, 10_000] {
            let w = self.w(ms);
            v.extend([w.velocity, w.acceleration, w.momentum, w.imbalance, w.micro_volatility, w.oscillation, w.persistence, w.range, w.range_position, w.frequency, w.breakout as f64, w.reversal as f64]);
        }
        v.extend([self.spread_points, self.spread_z, self.burst, self.speed_change]);
        v.into_iter().map(|x| if x.is_finite() { x } else { 0.0 }).collect()
    }

    pub fn vector_names() -> Vec<String> {
        let mut n = Vec::new();
        for w in ["500ms", "2s", "10s"] {
            for f in ["velocity", "acceleration", "momentum", "imbalance", "micro_volatility", "oscillation", "persistence", "range", "range_position", "frequency", "breakout", "reversal"] {
                n.push(format!("{f}_{w}"));
            }
        }
        n.extend(["spread_points", "spread_z", "burst", "speed_change"].map(String::from));
        n
    }
}

#[derive(Debug, Clone, Copy)]
struct Pt {
    ts: TimestampMs,
    mid: f64,
    spread: f64,
}

/// Rolling tick buffer of one symbol.
#[derive(Debug, Clone)]
pub struct TickWindows {
    cfg: FeatureConfig,
    point: f64,
    buf: VecDeque<Pt>,
    last: Option<RichTick>,
}

impl TickWindows {
    pub fn new(cfg: FeatureConfig, point: f64) -> TickWindows {
        TickWindows { cfg, point: if point > 0.0 { point } else { 1e-5 }, buf: VecDeque::new(), last: None }
    }

    pub fn set_point(&mut self, point: f64) {
        if point > 0.0 {
            self.point = point;
        }
    }

    pub fn point(&self) -> f64 {
        self.point
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn last(&self) -> Option<&RichTick> {
        self.last.as_ref()
    }

    /// Feed an in-order tick (from the sequencer's `Accepted`).
    pub fn push(&mut self, t: &RichTick) {
        if t.quality == TickQuality::AfterGap {
            self.buf.clear();
        }
        self.buf.push_back(Pt { ts: t.ts_ms, mid: t.mid() / self.point, spread: t.spread() / self.point });
        self.last = Some(*t);
        let horizon = self.cfg.horizon_ms();
        while self.buf.front().is_some_and(|p| t.ts_ms - p.ts > horizon) || self.buf.len() > self.cfg.max_ticks {
            self.buf.pop_front();
        }
    }

    /// Compute all features at the last tick. `None` before the first tick.
    pub fn features(&self) -> Option<TickFeatures> {
        let last = self.last?;
        let end = last.ts_ms;
        let windows: Vec<WindowFeatures> = self.cfg.windows_ms.iter().map(|&w| self.window(end, w)).collect();
        let longest = windows.last().cloned().unwrap_or_default();
        let one_s = windows.iter().find(|w| w.window_ms >= 1_000).cloned().unwrap_or_default();
        let five_s = windows.iter().find(|w| w.window_ms >= 5_000).cloned().unwrap_or_else(|| longest.clone());
        let burst = if longest.frequency > 0.0 { one_s.frequency / longest.frequency } else { 0.0 };
        let speed_change = if five_s.frequency > 0.0 { one_s.frequency / five_s.frequency - 1.0 } else { 0.0 };
        let spread_points = last.spread() / self.point;
        let (sm, ss) = {
            let pts: Vec<f64> = self.buf.iter().filter(|p| end - p.ts <= longest.effective_ms.max(1)).map(|p| p.spread).collect();
            let n = pts.len().max(1) as f64;
            let m = pts.iter().sum::<f64>() / n;
            (m, (pts.iter().map(|x| (x - m).powi(2)).sum::<f64>() / n).sqrt())
        };
        let spread_z = if ss > 1e-9 { (spread_points - sm) / ss } else { 0.0 };
        let f = longest.frequency;
        let activity = if f < 0.2 {
            "dormant"
        } else if f < 2.0 {
            "calme"
        } else if burst < 2.0 {
            "actif"
        } else {
            "rafale"
        };
        Some(TickFeatures {
            symbol: String::new(),
            ts_ms: end,
            bid: last.bid,
            ask: last.ask,
            spread_points,
            windows,
            burst,
            spread_z,
            speed_change,
            activity: activity.into(),
            degraded: last.quality != TickQuality::Ok,
            buffered: self.buf.len(),
        })
    }

    fn window(&self, end: TimestampMs, w: i64) -> WindowFeatures {
        let mut eff = w;
        let max_eff = (w as f64 * if self.cfg.adaptive { self.cfg.adaptive_max_factor } else { 1.0 }) as i64;
        let count = |e: i64| self.buf.iter().rev().take_while(|p| end - p.ts <= e).count();
        let mut n = count(eff);
        while self.cfg.adaptive && n < self.cfg.min_ticks && eff < max_eff {
            eff = (eff * 2).min(max_eff);
            n = count(eff);
        }
        let start = self.buf.len() - n;
        let pts: Vec<Pt> = self.buf.iter().skip(start).copied().collect();
        compute_window(w, eff, &pts)
    }
}

fn sign(x: f64, eps: f64) -> i8 {
    if x > eps {
        1
    } else if x < -eps {
        -1
    } else {
        0
    }
}

fn compute_window(w: i64, eff: i64, pts: &[Pt]) -> WindowFeatures {
    let mut f = WindowFeatures { window_ms: w, effective_ms: eff, ticks: pts.len(), range_position: 0.5, ..Default::default() };
    let secs = eff as f64 / 1000.0;
    f.frequency = pts.len() as f64 / secs;
    if pts.is_empty() {
        return f;
    }
    let first = pts[0];
    let last = pts[pts.len() - 1];
    f.spread_mean = pts.iter().map(|p| p.spread).sum::<f64>() / pts.len() as f64;
    f.spread_max = pts.iter().map(|p| p.spread).fold(0.0, f64::max);
    let hi = pts.iter().map(|p| p.mid).fold(f64::MIN, f64::max);
    let lo = pts.iter().map(|p| p.mid).fold(f64::MAX, f64::min);
    f.range = hi - lo;
    f.range_position = if f.range > 1e-9 { (last.mid - lo) / f.range } else { 0.5 };
    if pts.len() < 2 {
        return f;
    }
    f.displacement = last.mid - first.mid;
    let span = ((last.ts - first.ts) as f64 / 1000.0).max(secs / 10.0).max(0.001);
    f.velocity = f.displacement / span;
    f.mean_inter_tick_ms = (last.ts - first.ts) as f64 / (pts.len() - 1) as f64;

    let moves: Vec<f64> = pts.windows(2).map(|p| p[1].mid - p[0].mid).collect();
    let nz: Vec<f64> = moves.iter().copied().filter(|m| m.abs() > 1e-9).collect();
    let up = nz.iter().filter(|m| **m > 0.0).count() as f64;
    let down = nz.iter().filter(|m| **m < 0.0).count() as f64;
    if up + down > 0.0 {
        f.imbalance = (up - down) / (up + down);
    }
    let n = moves.len() as f64;
    let mean = moves.iter().sum::<f64>() / n;
    f.micro_volatility = (moves.iter().map(|m| (m - mean).powi(2)).sum::<f64>() / n).sqrt();
    f.momentum = if f.micro_volatility > 1e-9 { f.displacement / (f.micro_volatility * n.sqrt()) } else { 0.0 };
    if nz.len() >= 2 {
        let changes = nz.windows(2).filter(|p| p[0].signum() != p[1].signum()).count() as f64;
        f.oscillation = changes / (nz.len() - 1) as f64;
        let mut best = 1usize;
        let mut run = 1usize;
        for p in nz.windows(2) {
            if p[0].signum() == p[1].signum() {
                run += 1;
                best = best.max(run);
            } else {
                run = 1;
            }
        }
        f.persistence = best as f64 / nz.len() as f64;
    }
    // Halves (by time) for acceleration and reversal.
    let mid_ts = first.ts + (last.ts - first.ts) / 2;
    let split = pts.iter().position(|p| p.ts > mid_ts).unwrap_or(pts.len() - 1).max(1);
    let (a, b) = (&pts[..split], &pts[split - 1..]);
    let vel = |s: &[Pt]| -> f64 {
        if s.len() < 2 {
            return 0.0;
        }
        let dt = ((s[s.len() - 1].ts - s[0].ts) as f64 / 1000.0).max(0.001);
        (s[s.len() - 1].mid - s[0].mid) / dt
    };
    let (va, vb) = (vel(a), vel(b));
    let half = (span / 2.0).max(0.001);
    f.acceleration = (vb - va) / half;
    let eps = (f.micro_volatility * 1.5).max(0.5);
    let da = a[a.len() - 1].mid - a[0].mid;
    let db = b[b.len() - 1].mid - b[0].mid;
    let (sa, sb) = (sign(da, eps), sign(db, eps));
    if sa != 0 && sb != 0 && sa != sb {
        f.reversal = sb;
    }
    // Breakouts against the window's earlier part (all but the last 20 % of ticks).
    let cut = ((pts.len() as f64) * 0.8).floor() as usize;
    if cut >= 2 && cut < pts.len() {
        let prior_hi = pts[..cut].iter().map(|p| p.mid).fold(f64::MIN, f64::max);
        let prior_lo = pts[..cut].iter().map(|p| p.mid).fold(f64::MAX, f64::min);
        let recent = &pts[cut..];
        let went_above = recent.iter().any(|p| p.mid > prior_hi + 1e-9);
        let went_below = recent.iter().any(|p| p.mid < prior_lo - 1e-9);
        if last.mid > prior_hi + 1e-9 {
            f.breakout = 1;
        } else if last.mid < prior_lo - 1e-9 {
            f.breakout = -1;
        } else if went_above {
            f.false_breakout = 1;
        } else if went_below {
            f.false_breakout = -1;
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(ws: &mut TickWindows, start: i64, step_ms: i64, mids: &[f64]) -> i64 {
        let mut ts = start;
        for m in mids {
            ts += step_ms;
            let bid = m * 0.00001 - 0.00001;
            ws.push(&RichTick::basic(ts, bid, bid + 0.00002));
        }
        ts
    }

    #[test]
    fn steady_uptrend_has_positive_velocity_imbalance_and_persistence() {
        let mut ws = TickWindows::new(FeatureConfig::default(), 0.00001);
        let mids: Vec<f64> = (0..100).map(|i| 110_000.0 + i as f64).collect();
        feed(&mut ws, 1_000_000, 100, &mids);
        let f = ws.features().unwrap();
        let w2 = f.w(2_000);
        assert!(w2.ticks >= 20, "{}", w2.ticks);
        assert!((w2.velocity - 10.0).abs() < 1.0, "velocity {}", w2.velocity); // 1 pt / 100 ms
        assert_eq!(w2.imbalance, 1.0);
        assert_eq!(w2.persistence, 1.0);
        assert_eq!(w2.oscillation, 0.0);
        assert_eq!(w2.breakout, 1);
        assert!((f.spread_points - 2.0).abs() < 1e-6);
        assert_eq!(f.activity, "actif");
        assert_eq!(f.vector().len(), TickFeatures::vector_names().len());
    }

    #[test]
    fn oscillation_and_reversal_are_detected() {
        let mut ws = TickWindows::new(FeatureConfig::default(), 0.00001);
        let osc: Vec<f64> = (0..60).map(|i| 110_000.0 + if i % 2 == 0 { 0.0 } else { 3.0 }).collect();
        feed(&mut ws, 0, 100, &osc);
        let f = ws.features().unwrap();
        assert!(f.w(5_000).oscillation > 0.9);
        assert!(f.w(5_000).momentum.abs() < 1.0);

        let mut ws = TickWindows::new(FeatureConfig::default(), 0.00001);
        let mut v: Vec<f64> = (0..10).map(|i| 110_000.0 + 3.0 * i as f64).collect();
        v.extend((0..10).map(|i| 110_027.0 - 3.0 * i as f64));
        feed(&mut ws, 0, 100, &v);
        let f = ws.features().unwrap();
        assert_eq!(f.w(2_000).reversal, -1);
        assert!(f.w(2_000).acceleration < 0.0);
    }

    #[test]
    fn sparse_ticks_widen_the_window_and_gaps_reset() {
        let mut ws = TickWindows::new(FeatureConfig::default(), 0.00001);
        feed(&mut ws, 0, 400, &[110_000.0, 110_001.0, 110_002.0, 110_003.0, 110_004.0]);
        let f = ws.features().unwrap();
        let w = f.w(250);
        assert!(w.effective_ms > 250 && w.ticks >= 2, "{w:?}");
        let mut t = RichTick::basic(10_000_000, 1.1, 1.10002);
        t.quality = TickQuality::AfterGap;
        ws.push(&t);
        assert_eq!(ws.len(), 1);
        assert!(ws.features().unwrap().degraded);
    }

    #[test]
    fn false_breakout_is_flagged() {
        let mut ws = TickWindows::new(FeatureConfig { adaptive: false, ..Default::default() }, 0.00001);
        let mut v: Vec<f64> = (0..40).map(|i| 110_000.0 + (i % 4) as f64).collect(); // range 0..3
        v.extend([110_006.0, 110_007.0, 110_002.0, 110_001.0, 110_001.0, 110_002.0, 110_001.0, 110_002.0, 110_001.0, 110_002.0]);
        feed(&mut ws, 0, 50, &v);
        let f = ws.features().unwrap();
        assert_eq!(f.w(3_000).false_breakout, 1, "{:?}", f.w(3_000));
    }
}
