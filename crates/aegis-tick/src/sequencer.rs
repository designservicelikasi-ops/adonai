//! Tick validation, normalisation and sequencing (one sequencer per symbol).
//!
//! MQL5 may coalesce `NewTick` events, so the connector reads every tick since the
//! last one it sent with `CopyTicks` and numbers them. The sequencer checks what
//! arrives: invalid numbers, crossed quotes, duplicates, ticks older than the stream,
//! sequence holes (lost frames) and silences. A hole produces a recovery request
//! (time range) that the engine sends back to the connector (`CopyTicksRange`).

use crate::{RichTick, TickQuality, TickSource};
use aegis_types::TimestampMs;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SequencerConfig {
    /// Silence after which the next tick is marked `AfterGap` (ms).
    pub gap_ms: i64,
    /// A tick older than the stream by more than this is refused as out of order (ms).
    /// Within the tolerance it is accepted for storage but not for live analysis.
    pub reorder_tolerance_ms: i64,
    /// A mid-price jump larger than `spike_sigma` × recent tick volatility AND larger than
    /// `spike_min_points` marks the tick `Suspect`.
    pub spike_sigma: f64,
    pub spike_min_points: f64,
    /// Spread larger than this multiple of the recent median marks the tick `Suspect`.
    pub spread_spike_ratio: f64,
    /// Largest range requested from the terminal in one recovery (ms).
    pub max_recovery_ms: i64,
}

impl Default for SequencerConfig {
    fn default() -> Self {
        SequencerConfig { gap_ms: 30_000, reorder_tolerance_ms: 2_000, spike_sigma: 12.0, spike_min_points: 30.0, spread_spike_ratio: 6.0, max_recovery_ms: 600_000 }
    }
}

impl SequencerConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !(1_000..=3_600_000).contains(&self.gap_ms) {
            return Err("tick.sequencer.gap_ms must be within 1000..3600000".into());
        }
        if !(0..=60_000).contains(&self.reorder_tolerance_ms) {
            return Err("tick.sequencer.reorder_tolerance_ms must be within 0..60000".into());
        }
        if !(self.spike_sigma.is_finite() && self.spike_sigma >= 3.0) || !(self.spike_min_points.is_finite() && self.spike_min_points >= 0.0) {
            return Err("tick.sequencer spike thresholds are invalid".into());
        }
        if !(self.spread_spike_ratio.is_finite() && self.spread_spike_ratio >= 1.5) {
            return Err("tick.sequencer.spread_spike_ratio must be >= 1.5".into());
        }
        if !(10_000..=86_400_000).contains(&self.max_recovery_ms) {
            return Err("tick.sequencer.max_recovery_ms must be within 10000..86400000".into());
        }
        Ok(())
    }
}

/// What happened to one incoming tick.
#[derive(Debug, Clone, PartialEq)]
pub enum SeqOutcome {
    /// In order: feeds live analysis and storage.
    Accepted(RichTick),
    /// Older than the stream but within tolerance (recovered ticks, late frames):
    /// storage and learning only.
    Late(RichTick),
    Duplicate,
    Rejected(String),
}

/// Counters shown in the Live Market and Tick Data Lab pages.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SequencerStats {
    pub accepted: u64,
    pub late: u64,
    pub duplicates: u64,
    pub rejected: u64,
    pub suspect: u64,
    pub gaps: u64,
    /// Ticks the connector numbered but that never arrived (sequence holes).
    pub missing_by_seq: u64,
    pub recovered: u64,
    pub recovery_requests: u64,
    pub last_ts_ms: Option<TimestampMs>,
    pub last_recv_ms: Option<TimestampMs>,
    /// Median receive delay over the last ticks (engine clock − broker clock), ms.
    pub delay_median_ms: Option<i64>,
    pub last_reject: Option<String>,
}

/// A time range the engine should ask the terminal to re-send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryRequest {
    pub from_ms: TimestampMs,
    pub to_ms: TimestampMs,
}

#[derive(Debug, Clone)]
pub struct TickSequencer {
    cfg: SequencerConfig,
    point: f64,
    last: Option<RichTick>,
    last_seq: u64,
    recent_keys: VecDeque<(TimestampMs, u64, u64, u32)>,
    recent_moves: VecDeque<f64>,
    recent_spreads: VecDeque<f64>,
    recent_delays: VecDeque<i64>,
    pending_recovery: Vec<RecoveryRequest>,
    /// Set by `reset_sequence` (new connection): the first tick after it asks for the gap.
    reconnect_from: Option<TimestampMs>,
    pub stats: SequencerStats,
}

fn key(t: &RichTick) -> (TimestampMs, u64, u64, u32) {
    (t.ts_ms, t.bid.to_bits(), t.ask.to_bits(), t.flags)
}

fn median_f(v: &VecDeque<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s: Vec<f64> = v.iter().copied().collect();
    s.sort_by(|a, b| a.total_cmp(b));
    Some(s[s.len() / 2])
}

impl TickSequencer {
    pub fn new(cfg: SequencerConfig, point: f64) -> TickSequencer {
        TickSequencer {
            cfg,
            point: if point > 0.0 { point } else { 1e-5 },
            last: None,
            last_seq: 0,
            recent_keys: VecDeque::new(),
            recent_moves: VecDeque::new(),
            recent_spreads: VecDeque::new(),
            recent_delays: VecDeque::new(),
            pending_recovery: Vec::new(),
            reconnect_from: None,
            stats: SequencerStats::default(),
        }
    }

    pub fn set_point(&mut self, point: f64) {
        if point > 0.0 {
            self.point = point;
        }
    }

    pub fn last(&self) -> Option<&RichTick> {
        self.last.as_ref()
    }

    /// Recovery ranges detected since the last call.
    pub fn take_recovery_requests(&mut self) -> Vec<RecoveryRequest> {
        std::mem::take(&mut self.pending_recovery)
    }

    /// Forget the sequence numbering (new connection: the connector restarts at 1). The
    /// ticks missed while disconnected are requested when the first new tick arrives.
    pub fn reset_sequence(&mut self) {
        self.last_seq = 0;
        self.reconnect_from = self.last.map(|t| t.ts_ms);
    }

    fn remember(&mut self, t: &RichTick) {
        self.recent_keys.push_back(key(t));
        while self.recent_keys.len() > 256 {
            self.recent_keys.pop_front();
        }
    }

    pub fn push(&mut self, mut t: RichTick) -> SeqOutcome {
        let finite = t.bid.is_finite() && t.ask.is_finite() && t.last.is_finite() && t.volume.is_finite();
        if !finite || t.bid <= 0.0 || t.ask <= 0.0 || t.ts_ms <= 0 {
            return self.reject("prix ou horodatage invalide");
        }
        if t.ask < t.bid {
            return self.reject("cotation croisée (ask < bid)");
        }
        if t.volume < 0.0 {
            return self.reject("volume négatif");
        }
        if self.recent_keys.contains(&key(&t)) {
            self.stats.duplicates += 1;
            return SeqOutcome::Duplicate;
        }
        // Sequence holes: the connector numbers ticks per symbol, starting at 1 on each connection.
        let streamed = matches!(t.source, TickSource::Live | TickSource::Simulated);
        if t.seq > 0 && streamed {
            if self.last_seq > 0 && t.seq > self.last_seq + 1 {
                let missing = t.seq - self.last_seq - 1;
                self.stats.missing_by_seq += missing;
                if let Some(prev) = &self.last {
                    let from = prev.ts_ms;
                    let to = t.ts_ms.max(from).min(from + self.cfg.max_recovery_ms);
                    self.pending_recovery.push(RecoveryRequest { from_ms: from, to_ms: to });
                    self.stats.recovery_requests += 1;
                }
            }
            if t.seq > self.last_seq {
                self.last_seq = t.seq;
            }
        }
        if t.source == TickSource::Recovered {
            self.stats.recovered += 1;
        }
        if streamed {
            if let Some(from) = self.reconnect_from.take() {
                if t.ts_ms - from > 1_000 {
                    let to = t.ts_ms.min(from + self.cfg.max_recovery_ms);
                    self.pending_recovery.push(RecoveryRequest { from_ms: from, to_ms: to });
                    self.stats.recovery_requests += 1;
                }
            }
        }
        let Some(prev) = self.last else {
            self.remember(&t);
            self.accept_stats(&t);
            self.last = Some(t);
            return SeqOutcome::Accepted(t);
        };
        if t.ts_ms < prev.ts_ms {
            if prev.ts_ms - t.ts_ms > self.cfg.reorder_tolerance_ms && streamed {
                return self.reject(&format!("tick antérieur au flux de {} ms", prev.ts_ms - t.ts_ms));
            }
            self.remember(&t);
            self.stats.late += 1;
            return SeqOutcome::Late(t);
        }
        if t.source == TickSource::Recovered && t.ts_ms <= prev.ts_ms {
            self.remember(&t);
            self.stats.late += 1;
            return SeqOutcome::Late(t);
        }
        // Silence → the next tick starts fresh statistics.
        if t.ts_ms - prev.ts_ms > self.cfg.gap_ms {
            self.stats.gaps += 1;
            t.quality = TickQuality::AfterGap;
            self.recent_moves.clear();
        } else {
            let mv = (t.mid() - prev.mid()) / self.point;
            let sigma = if self.recent_moves.len() >= 20 {
                let n = self.recent_moves.len() as f64;
                let m = self.recent_moves.iter().sum::<f64>() / n;
                (self.recent_moves.iter().map(|x| (x - m).powi(2)).sum::<f64>() / n).sqrt()
            } else {
                f64::INFINITY
            };
            let spread_med = median_f(&self.recent_spreads);
            let spread_now = t.spread() / self.point;
            let jump = mv.abs() > self.cfg.spike_min_points && sigma.is_finite() && mv.abs() > self.cfg.spike_sigma * sigma.max(0.5);
            let wide = spread_med.is_some_and(|m| m > 0.0 && spread_now > self.cfg.spread_spike_ratio * m && self.recent_spreads.len() >= 20);
            if jump || wide {
                t.quality = TickQuality::Suspect;
                self.stats.suspect += 1;
            }
            self.recent_moves.push_back(mv);
            while self.recent_moves.len() > 200 {
                self.recent_moves.pop_front();
            }
        }
        self.remember(&t);
        self.accept_stats(&t);
        self.last = Some(t);
        SeqOutcome::Accepted(t)
    }

    fn accept_stats(&mut self, t: &RichTick) {
        self.stats.accepted += 1;
        self.stats.last_ts_ms = Some(t.ts_ms);
        self.stats.last_recv_ms = Some(t.recv_ms);
        self.recent_spreads.push_back(t.spread() / self.point);
        while self.recent_spreads.len() > 200 {
            self.recent_spreads.pop_front();
        }
        // Receive delay only means something for a real terminal (the simulator has its own clock).
        if t.source == TickSource::Live {
            self.recent_delays.push_back(t.delay_ms());
            while self.recent_delays.len() > 200 {
                self.recent_delays.pop_front();
            }
            let mut d: Vec<i64> = self.recent_delays.iter().copied().collect();
            d.sort_unstable();
            self.stats.delay_median_ms = d.get(d.len() / 2).copied();
        }
    }

    fn reject(&mut self, why: &str) -> SeqOutcome {
        self.stats.rejected += 1;
        self.stats.last_reject = Some(why.to_string());
        SeqOutcome::Rejected(why.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tk(ts: i64, bid: f64, seq: u64) -> RichTick {
        RichTick { seq, ..RichTick::basic(ts, bid, bid + 0.00010) }
    }

    #[test]
    fn rejects_invalid_and_crossed_quotes() {
        let mut s = TickSequencer::new(SequencerConfig::default(), 0.00001);
        assert!(matches!(s.push(tk(1, f64::NAN, 0)), SeqOutcome::Rejected(_)));
        let crossed = RichTick { ask: 1.0, ..RichTick::basic(5, 1.1, 1.1) };
        assert!(matches!(s.push(crossed), SeqOutcome::Rejected(_)));
        assert_eq!(s.stats.rejected, 2);
    }

    #[test]
    fn detects_duplicates_and_late_ticks() {
        let mut s = TickSequencer::new(SequencerConfig::default(), 0.00001);
        assert!(matches!(s.push(tk(100_000, 1.1, 1)), SeqOutcome::Accepted(_)));
        assert_eq!(s.push(tk(100_000, 1.1, 1)), SeqOutcome::Duplicate);
        assert!(matches!(s.push(tk(101_000, 1.1001, 2)), SeqOutcome::Accepted(_)));
        // 500 ms older than the stream: late (storage only)
        assert!(matches!(s.push(tk(100_500, 1.1002, 0)), SeqOutcome::Late(_)));
        // 10 s older: refused
        match s.push(tk(91_000, 1.1003, 0)) {
            SeqOutcome::Rejected(why) => assert!(why.contains("antérieur")),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn sequence_hole_requests_recovery() {
        let mut s = TickSequencer::new(SequencerConfig::default(), 0.00001);
        s.push(tk(1_000, 1.1, 1));
        s.push(tk(1_100, 1.1001, 2));
        s.push(tk(1_900, 1.1002, 6)); // 3, 4, 5 missing
        assert_eq!(s.stats.missing_by_seq, 3);
        let r = s.take_recovery_requests();
        assert_eq!(r, vec![RecoveryRequest { from_ms: 1_100, to_ms: 1_900 }]);
        assert!(s.take_recovery_requests().is_empty());
        // recovered ticks inside the hole are stored as late, never re-fed to live analysis
        let rec = RichTick { source: TickSource::Recovered, ..tk(1_500, 1.10015, 0) };
        assert!(matches!(s.push(rec), SeqOutcome::Late(_)));
        assert_eq!(s.stats.recovered, 1);
    }

    #[test]
    fn reconnection_requests_the_ticks_missed_while_disconnected() {
        let mut s = TickSequencer::new(SequencerConfig::default(), 0.00001);
        s.push(tk(100_000, 1.1, 1));
        s.push(tk(100_100, 1.1001, 2));
        s.reset_sequence();
        // the connector restarts at 1, 20 s later: not a hole, but the 20 s are requested
        assert!(matches!(s.push(tk(120_100, 1.1002, 1)), SeqOutcome::Accepted(_)));
        assert_eq!(s.stats.missing_by_seq, 0);
        assert_eq!(s.take_recovery_requests(), vec![RecoveryRequest { from_ms: 100_100, to_ms: 120_100 }]);
        s.push(tk(120_200, 1.1003, 2));
        assert!(s.take_recovery_requests().is_empty());
    }

    #[test]
    fn silence_marks_after_gap_and_spikes_are_suspect() {
        let mut s = TickSequencer::new(SequencerConfig::default(), 0.00001);
        let mut ts = 1_000;
        let mut bid = 1.1;
        for i in 0..50 {
            ts += 100;
            bid += if i % 2 == 0 { 0.00001 } else { -0.00001 };
            assert!(matches!(s.push(tk(ts, bid, 0)), SeqOutcome::Accepted(t) if t.quality == TickQuality::Ok));
        }
        // 100-point jump against ~1-point noise
        match s.push(tk(ts + 100, bid + 0.00100, 0)) {
            SeqOutcome::Accepted(t) => assert_eq!(t.quality, TickQuality::Suspect),
            o => panic!("{o:?}"),
        }
        match s.push(tk(ts + 100 + 60_000, bid, 0)) {
            SeqOutcome::Accepted(t) => assert_eq!(t.quality, TickQuality::AfterGap),
            o => panic!("{o:?}"),
        }
        assert_eq!(s.stats.gaps, 1);
        assert_eq!(s.stats.suspect, 1);
    }
}
