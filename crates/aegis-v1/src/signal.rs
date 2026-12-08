//! M1/M2 signal evaluated ONCE per M1 candle, at the end of the observation window.
//!
//! - The candles are built here from the ticks themselves (Bid, like MT5): the opening of a
//!   candle is the Bid of the first tick received in its slot, the current price is the Bid of
//!   the last tick. M1 slots start on the minute, M2 slots on even minutes (broker time).
//! - The window ends `window` after the opening of the M1 slot (timestamp of the slot, broker
//!   time). The M2 slot starts at the same time or one minute earlier, so when M1 has reached
//!   its window M2 has too; both elapsed times are recorded and checked anyway.
//! - The colours are read on the prices AS OF the end of the window (last tick at or before
//!   it). The end of the window is known when the first later tick arrives: that tick triggers
//!   the evaluation. No later tick in the same minute = window missed (no decision).
//! - current > open = green, current < open = red, equal = neutral (no signal).
//!   Green + green = BUY, red + red = SELL, anything else = no signal, with the reason.
//! - A data gap (two ticks more than `max_gap` apart, a disconnection, a hole reported by the
//!   tick sequencer) lies between the last tick received and the next one. A candle whose slot
//!   STARTS in a gap (or before the first tick after a start-up) has an unknown opening: it gives
//!   no signal. A candle opened before the gap keeps its known opening (the gap changes neither
//!   its first tick nor the price read after the gap). A gap across the end of a window makes
//!   that window missed. Nothing is filled in.
//! - Each M1 slot is evaluated at most once (`last_evaluated`, saved by the caller): a repeated
//!   tick, a reconnection or a restart never produces a second evaluation of the same minute.

use aegis_types::Side;
use serde::{Deserialize, Serialize};

pub const M1_MS: i64 = 60_000;
pub const M2_MS: i64 = 120_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    Green,
    Red,
    Neutral,
}

impl Color {
    pub fn label(self) -> &'static str {
        match self {
            Color::Green => "verte",
            Color::Red => "rouge",
            Color::Neutral => "neutre",
        }
    }
}

/// Colour of a candle: current price against its opening. Equal prices (to the last
/// representable digit) are neutral.
pub fn color(open: f64, current: f64) -> Color {
    let tol = 1e-9 * open.abs().max(1.0);
    if (current - open).abs() <= tol {
        Color::Neutral
    } else if current > open {
        Color::Green
    } else {
        Color::Red
    }
}

pub fn slot_of(ts: i64, len: i64) -> i64 {
    ts.div_euclid(len) * len
}

/// `HH:MM:SS` of a broker timestamp.
pub fn hms(ts: i64) -> String {
    let s = ts.div_euclid(1_000).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", s / 3_600, s / 60 % 60, s % 60)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandleRead {
    /// "M1" or "M2".
    pub timeframe: String,
    pub open_ts: i64,
    pub open: f64,
    /// Price read (Bid of the last tick at or before the end of the window).
    pub price: f64,
    pub price_ts: i64,
    /// Time elapsed since the opening of the candle at the end of the window.
    pub elapsed_ms: i64,
    /// `None` when the opening is unknown (data gap): no colour is given.
    pub color: Option<Color>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// M1 and M2 agree: BUY or SELL.
    Signal,
    /// Read, but no signal (opposite colours, neutral candle, unknown opening).
    NoSignal,
    /// The window could not be read in time (no tick, data interrupted).
    Missed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evaluation {
    /// Opening of the M1 candle evaluated (also the anti-duplicate key of the minute).
    pub m1_open_ts: i64,
    pub m2_open_ts: i64,
    /// End of the observation window.
    pub expiry_ts: i64,
    /// Broker time of the tick that revealed the end of the window.
    pub decided_ts: i64,
    pub m1: Option<CandleRead>,
    pub m2: Option<CandleRead>,
    pub outcome: Outcome,
    pub signal: Option<Side>,
    pub reason: String,
}

impl Evaluation {
    /// How late after the end of the window the decision is taken (broker time).
    pub fn delay_ms(&self) -> i64 {
        self.decided_ts - self.expiry_ts
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Forming {
    open_ts: i64,
    open: f64,
    /// The first tick of the slot was received with continuous data since before the slot.
    known: bool,
}

/// What the candles look like right now (for display): not a decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveCandles {
    pub last_ts: i64,
    pub m1_open_ts: i64,
    pub m1_open: f64,
    pub m1_color: Option<Color>,
    pub m2_open_ts: i64,
    pub m2_open: f64,
    pub m2_color: Option<Color>,
    pub price: f64,
    /// End of the window of the current minute.
    pub window_end_ts: i64,
    pub evaluated: bool,
    /// Data has been continuous since this time (broker); the candles opened before have an
    /// unknown opening.
    pub continuous_since: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignalEngine {
    window_ms: i64,
    max_gap_ms: i64,
    last: Option<(i64, f64)>,
    continuous_since: Option<i64>,
    gap_pending: bool,
    m1: Option<Forming>,
    m2: Option<Forming>,
    last_evaluated: Option<i64>,
}

impl SignalEngine {
    /// `last_evaluated`: the last M1 slot already evaluated (restored after a restart).
    pub fn new(window_ms: i64, max_gap_ms: i64, last_evaluated: Option<i64>) -> Self {
        SignalEngine { window_ms, max_gap_ms, last: None, continuous_since: None, gap_pending: false, m1: None, m2: None, last_evaluated }
    }

    pub fn last_evaluated(&self) -> Option<i64> {
        self.last_evaluated
    }

    pub fn window_ms(&self) -> i64 {
        self.window_ms
    }

    /// Data interrupted (disconnection, ticks reported missing): the candles in progress lose
    /// their known opening.
    pub fn mark_gap(&mut self) {
        self.gap_pending = true;
    }

    fn done(&self, slot: i64) -> bool {
        self.last_evaluated.is_some_and(|l| l >= slot)
    }

    fn missed(&self, m1: i64, at: i64, why: String) -> Evaluation {
        Evaluation {
            m1_open_ts: m1,
            m2_open_ts: slot_of(m1, M2_MS),
            expiry_ts: m1 + self.window_ms,
            decided_ts: at,
            m1: None,
            m2: None,
            outcome: Outcome::Missed,
            signal: None,
            reason: format!("fenêtre de {} manquée : {why}", hms(m1)),
        }
    }

    fn read(&self, tf: &str, f: Forming, price: f64, price_ts: i64, expiry: i64) -> CandleRead {
        let elapsed = expiry - f.open_ts;
        let problem = if !f.known {
            Some(format!("{tf} : ouverture inconnue (la bougie a ouvert à {} pendant un trou de données ou avant le démarrage)", hms(f.open_ts)))
        } else if elapsed < self.window_ms {
            Some(format!("{tf} : fenêtre pas encore atteinte ({elapsed} ms)"))
        } else {
            None
        };
        CandleRead {
            timeframe: tf.into(),
            open_ts: f.open_ts,
            open: f.open,
            price,
            price_ts,
            elapsed_ms: elapsed,
            color: if problem.is_none() { Some(color(f.open, price)) } else { None },
            problem,
        }
    }

    fn evaluate(&self, m1: Forming, m2: Forming, at: i64, price_ts: i64, price: f64) -> Evaluation {
        let expiry = m1.open_ts + self.window_ms;
        let r1 = self.read("M1", m1, price, price_ts, expiry);
        let r2 = self.read("M2", m2, price, price_ts, expiry);
        let (outcome, signal, reason) = match (r1.color, r2.color) {
            (Some(Color::Green), Some(Color::Green)) => (Outcome::Signal, Some(Side::Buy), "M1 verte et M2 verte : BUY".to_string()),
            (Some(Color::Red), Some(Color::Red)) => (Outcome::Signal, Some(Side::Sell), "M1 rouge et M2 rouge : SELL".to_string()),
            (Some(a), Some(b)) if a == Color::Neutral || b == Color::Neutral => {
                (Outcome::NoSignal, None, format!("M1 {} et M2 {} : bougie neutre (prix égal à l'ouverture), pas d'entrée", a.label(), b.label()))
            }
            (Some(a), Some(b)) => (Outcome::NoSignal, None, format!("M1 {} et M2 {} : sens opposés, pas d'entrée", a.label(), b.label())),
            _ => {
                let p: Vec<String> = [&r1.problem, &r2.problem].into_iter().flatten().cloned().collect();
                (Outcome::NoSignal, None, format!("pas de signal : {}", p.join(" ; ")))
            }
        };
        Evaluation { m1_open_ts: m1.open_ts, m2_open_ts: m2.open_ts, expiry_ts: expiry, decided_ts: at, m1: Some(r1), m2: Some(r2), outcome, signal, reason }
    }

    /// One tick (broker time, Bid). Returns the evaluations it triggered (0, 1 or 2).
    /// Ticks older than the last one, or with an invalid price, are ignored.
    pub fn on_tick(&mut self, ts: i64, bid: f64) -> Vec<Evaluation> {
        if !(bid.is_finite() && bid > 0.0) || self.last.is_some_and(|(lt, _)| ts < lt) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let gap = self.gap_pending || self.last.is_some_and(|(lt, _)| ts - lt > self.max_gap_ms);
        // 1. The window of the minute in progress ends before this tick.
        if let (Some((lt, lb)), Some(m1), Some(m2)) = (self.last, self.m1, self.m2) {
            let expiry = m1.open_ts + self.window_ms;
            if !self.done(m1.open_ts) && lt <= expiry && ts > expiry {
                let ev = if gap {
                    self.missed(m1.open_ts, ts, format!("données interrompues avant la fin de la fenêtre (aucun tick reçu entre {} et {})", hms(lt), hms(ts)))
                } else if ts >= m1.open_ts + M1_MS {
                    self.missed(m1.open_ts, ts, format!("aucun tick entre la fin de la fenêtre et la fin de la minute (tick suivant à {})", hms(ts)))
                } else {
                    self.evaluate(m1, m2, ts, lt, lb)
                };
                self.last_evaluated = Some(m1.open_ts);
                out.push(ev);
            }
        }
        // 2. Continuity of the data.
        if gap || self.continuous_since.is_none() {
            self.continuous_since = Some(ts);
            self.gap_pending = false;
        }
        // 3. The tick joins (or opens) the candles.
        let s1 = slot_of(ts, M1_MS);
        let s2 = slot_of(ts, M2_MS);
        let known = |slot: i64| self.continuous_since.is_some_and(|c| c <= slot);
        if self.m1.map(|f| f.open_ts) != Some(s1) {
            self.m1 = Some(Forming { open_ts: s1, open: bid, known: known(s1) });
            if ts > s1 + self.window_ms && !self.done(s1) {
                out.push(self.missed(s1, ts, format!("premier tick de la minute reçu à {}, après la fin de la fenêtre", hms(ts))));
                self.last_evaluated = Some(s1);
            }
        }
        if self.m2.map(|f| f.open_ts) != Some(s2) {
            self.m2 = Some(Forming { open_ts: s2, open: bid, known: known(s2) });
        }
        self.last = Some((ts, bid));
        out
    }

    pub fn live(&self) -> Option<LiveCandles> {
        let (ts, price) = self.last?;
        let m1 = self.m1?;
        let m2 = self.m2?;
        Some(LiveCandles {
            last_ts: ts,
            m1_open_ts: m1.open_ts,
            m1_open: m1.open,
            m1_color: m1.known.then(|| color(m1.open, price)),
            m2_open_ts: m2.open_ts,
            m2_open: m2.open,
            m2_color: m2.known.then(|| color(m2.open, price)),
            price,
            window_end_ts: m1.open_ts + self.window_ms,
            evaluated: self.done(m1.open_ts),
            continuous_since: self.continuous_since,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 06:00:00 broker time, an even minute.
    const T0: i64 = 1_765_000_800_000;
    const S: i64 = 1_000;

    fn engine(window_s: i64) -> SignalEngine {
        SignalEngine::new(window_s * S, 60 * S, None)
    }

    /// Feeds `(offset_ms, bid)` ticks and returns every evaluation.
    fn feed(e: &mut SignalEngine, ticks: &[(i64, f64)]) -> Vec<Evaluation> {
        ticks.iter().flat_map(|(o, b)| e.on_tick(T0 + o, *b)).collect()
    }

    /// Continuous data from one minute before T0 so that the M2 starting at T0 has a known
    /// opening.
    fn warm(e: &mut SignalEngine) {
        for i in 0..12 {
            e.on_tick(T0 - 60 * S + i * 5 * S, 1.1000);
        }
    }

    #[test]
    fn slots_and_colours() {
        assert_eq!(T0 % M2_MS, 0, "T0 doit être une minute paire");
        assert_eq!(color(1.1, 1.1001), Color::Green);
        assert_eq!(color(1.1, 1.0999), Color::Red);
        assert_eq!(color(1.1, 1.1), Color::Neutral);
        assert_eq!(hms(T0 + 65 * S), "06:01:05");
        assert_eq!(slot_of(T0 + 61 * S, M2_MS), T0);
        assert_eq!(slot_of(T0 + 121 * S, M2_MS), T0 + 120 * S);
    }

    #[test]
    fn green_and_green_is_buy() {
        let mut e = engine(10);
        warm(&mut e);
        let ev = feed(&mut e, &[(0, 1.1000), (4 * S, 1.1002), (9 * S, 1.1003), (11 * S, 1.0990)]);
        assert_eq!(ev.len(), 1, "{ev:?}");
        assert_eq!(ev[0].signal, Some(Side::Buy), "{}", ev[0].reason);
        // Read on the price at the end of the window (09 s), not on the tick that revealed it.
        assert_eq!(ev[0].m1.as_ref().unwrap().price, 1.1003);
        assert_eq!(ev[0].delay_ms(), S);
    }

    #[test]
    fn red_and_red_is_sell() {
        let mut e = engine(10);
        warm(&mut e);
        let ev = feed(&mut e, &[(0, 1.1000), (8 * S, 1.0995), (12 * S, 1.0996)]);
        assert_eq!(ev[0].signal, Some(Side::Sell), "{}", ev[0].reason);
        assert_eq!(ev[0].outcome, Outcome::Signal);
    }

    #[test]
    fn opposite_colours_give_no_entry() {
        let mut e = engine(10);
        warm(&mut e);
        // M2 opened at 12:00 at 1.1000; M1 of 12:01 opens at 1.1010 (M2 green) and goes down.
        let ev = feed(&mut e, &[(0, 1.1000), (30 * S, 1.1010), (60 * S, 1.1010), (65 * S, 1.1005), (71 * S, 1.1005)]);
        let last = ev.last().unwrap();
        assert_eq!(last.m1_open_ts, T0 + 60 * S);
        assert_eq!(last.m1.as_ref().unwrap().color, Some(Color::Red));
        assert_eq!(last.m2.as_ref().unwrap().color, Some(Color::Green));
        assert_eq!(last.signal, None);
        assert!(last.reason.contains("sens opposés"), "{}", last.reason);
    }

    #[test]
    fn a_neutral_candle_gives_no_entry() {
        let mut e = engine(10);
        warm(&mut e);
        let ev = feed(&mut e, &[(0, 1.1000), (5 * S, 1.1000), (11 * S, 1.1004)]);
        assert_eq!(ev[0].signal, None);
        assert_eq!(ev[0].m1.as_ref().unwrap().color, Some(Color::Neutral));
        assert!(ev[0].reason.contains("neutre"));
    }

    #[test]
    fn nothing_is_evaluated_before_the_window_and_only_once_after() {
        for w in [5, 10] {
            let mut e = engine(w);
            warm(&mut e);
            // Ticks every 500 ms up to the end of the window: nothing.
            let mut t = 0;
            while t <= w * S {
                assert!(e.on_tick(T0 + t, 1.1000 + t as f64 * 1e-8).is_empty(), "évalué trop tôt à {t} ms (fenêtre {w} s)");
                t += 500;
            }
            // First tick after the window: one evaluation, at exactly window seconds.
            let ev = e.on_tick(T0 + w * S + 1, 1.1001);
            assert_eq!(ev.len(), 1);
            assert_eq!(ev[0].expiry_ts, T0 + w * S);
            assert_eq!(ev[0].m1.as_ref().unwrap().elapsed_ms, w * S);
            assert_eq!(ev[0].signal, Some(Side::Buy));
            // The rest of the minute (and the same tick repeated): nothing more.
            for t in (w * S + 1..59 * S).step_by(700) {
                assert!(e.on_tick(T0 + t, 1.1002).is_empty());
            }
            assert!(e.on_tick(T0 + 59 * S, 1.1002).is_empty());
            assert!(e.on_tick(T0 + 59 * S, 1.1002).is_empty());
        }
    }

    #[test]
    fn m1_and_m2_with_different_openings_both_reach_the_window() {
        // Odd minute: M2 opened one minute before M1.
        let mut e = engine(5);
        warm(&mut e);
        let ev = feed(&mut e, &[(0, 1.1000), (30 * S, 1.1001), (60 * S, 1.1002), (63 * S, 1.1004), (66 * S, 1.1004)]);
        let ev = ev.last().unwrap();
        let (m1, m2) = (ev.m1.as_ref().unwrap(), ev.m2.as_ref().unwrap());
        assert_eq!((m1.open_ts, m2.open_ts), (T0 + 60 * S, T0));
        assert_eq!((m1.elapsed_ms, m2.elapsed_ms), (5 * S, 65 * S));
        assert_eq!((m1.open, m2.open), (1.1002, 1.1000));
        assert_eq!(ev.signal, Some(Side::Buy));
    }

    #[test]
    fn unknown_opening_after_a_start_or_a_gap_gives_no_signal() {
        // Started in the middle of the minute: the opening of M1 and M2 is unknown.
        let mut e = engine(10);
        let ev = feed(&mut e, &[(3 * S, 1.1000), (9 * S, 1.1005), (11 * S, 1.1006)]);
        assert_eq!(ev[0].signal, None);
        assert!(ev[0].reason.contains("ouverture inconnue"), "{}", ev[0].reason);
        // Next minute: M1 known, M2 (opened at 12:00) still unknown.
        let ev = feed(&mut e, &[(60 * S, 1.1000), (70 * S, 1.1005), (71 * S, 1.1005)]);
        assert_eq!(ev[0].m1.as_ref().unwrap().color, Some(Color::Green));
        assert_eq!(ev[0].m2.as_ref().unwrap().color, None);
        assert_eq!(ev[0].signal, None);
        // 12:02: both known.
        let ev = feed(&mut e, &[(120 * S, 1.1000), (125 * S, 1.1005), (131 * S, 1.1005)]);
        assert_eq!(ev[0].signal, Some(Side::Buy));
        // A disconnection across the end of the window of 12:04: that window is missed.
        feed(&mut e, &[(180 * S, 1.1000), (240 * S, 1.1000), (245 * S, 1.1001)]);
        e.mark_gap();
        let ev = feed(&mut e, &[(252 * S, 1.1003)]);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].outcome, Outcome::Missed, "{}", ev[0].reason);
        // M2 of 12:04 opened BEFORE the cut: its opening (1.1000) is still known. Seen in real
        // conditions on 2026-12-08 (MT5 reconnection at 11:52:30 → 11:52:45).
        let ev = feed(&mut e, &[(300 * S, 1.1003), (305 * S, 1.1004), (311 * S, 1.1004)]);
        assert_eq!(ev[0].m2.as_ref().unwrap().open, 1.1000);
        assert_eq!(ev[0].signal, Some(Side::Buy), "{}", ev[0].reason);
        // A cut across the opening of 12:06 (M1 and M2): both unknown.
        feed(&mut e, &[(355 * S, 1.1004)]);
        e.mark_gap();
        let ev = feed(&mut e, &[(362 * S, 1.1000), (365 * S, 1.1001), (371 * S, 1.1002)]);
        assert_eq!(ev[0].signal, None);
        assert!(ev[0].m1.as_ref().unwrap().problem.is_some() && ev[0].m2.as_ref().unwrap().problem.is_some(), "{ev:?}");
        // Two ticks more than 60 s apart = a gap too.
        let mut e = engine(10);
        warm(&mut e);
        let ev = feed(&mut e, &[(0, 1.1000), (5 * S, 1.1001), (70 * S, 1.1002), (75 * S, 1.1003), (81 * S, 1.1004)]);
        assert!(ev.iter().all(|e| e.signal.is_none()), "{ev:?}");
        assert!(ev.iter().any(|e| e.outcome == Outcome::Missed));
    }

    #[test]
    fn a_window_without_a_tick_in_time_is_missed_not_guessed() {
        let mut e = engine(10);
        warm(&mut e);
        // Last tick at 08 s, next one in the following minute: no decision for 12:00.
        let ev = feed(&mut e, &[(0, 1.1000), (8 * S, 1.1005), (61 * S, 1.1006)]);
        assert_eq!(ev[0].outcome, Outcome::Missed);
        assert_eq!(ev[0].m1_open_ts, T0);
        // First tick of 12:02 after its window: missed too.
        let ev = feed(&mut e, &[(70 * S, 1.1006), (100 * S, 1.1006), (120 * S + 15 * S, 1.1007)]);
        assert!(ev.iter().any(|v| v.m1_open_ts == T0 + 120 * S && v.outcome == Outcome::Missed), "{ev:?}");
    }

    #[test]
    fn repeated_or_older_ticks_and_restarts_never_evaluate_a_minute_twice() {
        let mut e = engine(10);
        warm(&mut e);
        let ticks = [(0, 1.1000), (5 * S, 1.1002), (11 * S, 1.1003)];
        assert_eq!(feed(&mut e, &ticks).len(), 1);
        // The same ticks again (reconnection replay), and older ones: nothing.
        assert!(feed(&mut e, &ticks).is_empty());
        assert!(feed(&mut e, &[(-5 * S, 1.2)]).is_empty());
        // Restart: a new engine restored with the last evaluated minute.
        let mut r = SignalEngine::new(10 * S, 60 * S, e.last_evaluated());
        warm(&mut r);
        assert!(feed(&mut r, &ticks).is_empty());
        assert!(feed(&mut r, &[(12 * S, 1.1003), (40 * S, 1.1001)]).is_empty());
    }

    #[test]
    fn invalid_prices_are_ignored_and_live_candles_are_shown() {
        let mut e = engine(10);
        assert!(e.live().is_none());
        warm(&mut e);
        assert!(e.on_tick(T0, f64::NAN).is_empty());
        assert!(e.on_tick(T0, 0.0).is_empty());
        e.on_tick(T0, 1.1000);
        e.on_tick(T0 + 3 * S, 1.1004);
        let l = e.live().unwrap();
        assert_eq!((l.m1_color, l.m2_color), (Some(Color::Green), Some(Color::Green)));
        assert_eq!(l.window_end_ts, T0 + 10 * S);
        assert!(!l.evaluated);
    }
}
