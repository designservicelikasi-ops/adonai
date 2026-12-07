//! BASE M1/M2 COLOUR — the user's base strategy.
//!
//! A red candle (close < open) = sellers dominate; a green candle (close > open) = buyers
//! dominate. When the candles of ALL the configured timeframes (M1 and M2 by default) have the
//! same colour at the same time, the base signal is that side: all red -> SELL, all green -> BUY.
//!
//! - `use_forming = true` (default): the colour of the candles IN PROGRESS, read live. The M1
//!   candle in progress is built by the engine from every tick (Bid, like MT5); a candle of N
//!   minutes in progress = the closed M1 candles of its N-minute slot + the M1 in progress.
//! - `use_forming = false`: the last CLOSED candle of each timeframe, rebuilt from closed M1
//!   candles (a slot with a missing minute gives no colour: a data gap is never filled in).
//! - A candle whose body is not larger than `min_body_points` has no colour (doji): no signal.
//!
//! This module only PROPOSES a side with its reasons. The target, the exits, the costs, the risk
//! limits and the authorisation to trade are decided elsewhere. By default the strategy places
//! no individual stop-loss of its own (`exits.no_individual_stop = true`): the position is
//! closed by its take-profit or the exit rules; the Risk Guardian's global protections and its
//! emergency stop at the broker remain, and cannot be switched off from here.

use crate::features::TickFeatures;
use crate::fusion::MarketContext;
use crate::indic::CtxBar;
use crate::named::point_of;
use crate::strategies::{Exits, TickSignal, TickStrategy};
use aegis_types::Side;
use serde::{Deserialize, Serialize};

pub const COLOR: &str = "m1m2_color";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorParams {
    /// Candle lengths in minutes that must agree (1 = M1, 2 = M2, ...). 1..=60, each one a
    /// divisor of 60 so that its slots start on the hour like MT5's.
    pub timeframes_min: Vec<u32>,
    /// Read the candles in progress (live) instead of the last closed ones.
    pub use_forming: bool,
    /// A body (|close − open|) not larger than this many points has no colour.
    pub min_body_points: f64,
    /// With `use_forming`: at least this share (0..0.95) of the SHORTEST candle must have
    /// elapsed before its colour is used (0 = from the first tick).
    pub min_elapsed_share: f64,
    pub allow_buy: bool,
    pub allow_sell: bool,
    /// Target, stop distance used for sizing, maximum spread, individual stop or not.
    pub exits: Exits,
}

impl Default for ColorParams {
    fn default() -> Self {
        ColorParams {
            timeframes_min: vec![1, 2],
            use_forming: true,
            min_body_points: 0.0,
            min_elapsed_share: 0.0,
            allow_buy: true,
            allow_sell: true,
            exits: Exits { no_individual_stop: true, ..Exits::default() },
        }
    }
}

impl ColorParams {
    pub fn validate(&self) -> Result<(), String> {
        if self.timeframes_min.is_empty() || self.timeframes_min.len() > 4 {
            return Err("M1/M2 couleur : 1 à 4 unités de temps".into());
        }
        if self.timeframes_min.iter().any(|m| !(1..=60).contains(m) || 60 % m != 0) {
            return Err("M1/M2 couleur : unités en minutes parmi 1, 2, 3, 4, 5, 6, 10, 12, 15, 20, 30, 60".into());
        }
        let mut d = self.timeframes_min.clone();
        d.sort_unstable();
        d.dedup();
        if d.len() != self.timeframes_min.len() {
            return Err("M1/M2 couleur : unité de temps en double".into());
        }
        if !(self.min_body_points.is_finite() && (0.0..=10_000.0).contains(&self.min_body_points)) {
            return Err("M1/M2 couleur : corps minimal invalide (0..10000 points)".into());
        }
        if !(self.min_elapsed_share.is_finite() && (0.0..=0.95).contains(&self.min_elapsed_share)) {
            return Err("M1/M2 couleur : part écoulée minimale invalide (0..0.95)".into());
        }
        if !self.allow_buy && !self.allow_sell {
            return Err("M1/M2 couleur : autoriser au moins BUY ou SELL".into());
        }
        self.exits.validate()
    }
}

/// Colour of one candle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    Green,
    Red,
    /// Body too small to say.
    Neutral,
}

impl Color {
    pub fn label(self) -> &'static str {
        match self {
            Color::Green => "verte",
            Color::Red => "rouge",
            Color::Neutral => "sans couleur",
        }
    }
}

pub fn color_of(c: &CtxBar, min_body: f64) -> Color {
    let body = c.close - c.open;
    if body.abs() <= min_body || body == 0.0 {
        Color::Neutral
    } else if body > 0.0 {
        Color::Green
    } else {
        Color::Red
    }
}

fn merge(bars: &[CtxBar], open_ts: i64) -> Option<CtxBar> {
    let first = bars.first()?;
    Some(CtxBar {
        open_ts,
        open: first.open,
        high: bars.iter().map(|b| b.high).fold(f64::MIN, f64::max),
        low: bars.iter().map(|b| b.low).fold(f64::MAX, f64::min),
        close: bars.last()?.close,
    })
}

/// The N-minute candle in progress at `now`: closed M1 candles of the slot + the M1 in progress.
/// `None` when a minute of the slot is missing or the M1 in progress is not the current minute.
pub fn forming_candle(closed_m1: &[CtxBar], forming_m1: Option<&CtxBar>, minutes: u32, now: i64) -> Result<CtxBar, String> {
    let len = minutes as i64 * 60_000;
    let slot = now.div_euclid(len) * len;
    let minute = now.div_euclid(60_000) * 60_000;
    let f = forming_m1.ok_or("aucune bougie M1 en cours (pas encore de tick dans cette minute)")?;
    if f.open_ts != minute {
        return Err("bougie M1 en cours pas encore ouverte dans la minute courante".into());
    }
    let mut parts: Vec<CtxBar> = closed_m1.iter().filter(|b| b.open_ts >= slot && b.open_ts < minute).copied().collect();
    let expected = ((minute - slot) / 60_000) as usize;
    if parts.len() != expected {
        return Err(format!("M{minutes} : {} minute(s) sur {expected} connues dans la tranche en cours (trou de données)", parts.len()));
    }
    parts.push(*f);
    merge(&parts, slot).ok_or_else(|| "bougie vide".into())
}

/// The last CLOSED N-minute candle before `now`, rebuilt from closed M1 candles.
pub fn closed_candle(closed_m1: &[CtxBar], minutes: u32, now: i64) -> Result<CtxBar, String> {
    let len = minutes as i64 * 60_000;
    let slot = now.div_euclid(len) * len - len;
    let parts: Vec<CtxBar> = closed_m1.iter().filter(|b| b.open_ts >= slot && b.open_ts < slot + len).copied().collect();
    if parts.len() != minutes as usize {
        return Err(format!("M{minutes} clôturée : {} minute(s) sur {minutes} connues (trou de données)", parts.len()));
    }
    merge(&parts, slot).ok_or_else(|| "bougie vide".into())
}

/// Reading of every configured timeframe, with the reason when it fails.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorReading {
    pub minutes: u32,
    pub candle: Option<CtxBar>,
    pub color: Option<Color>,
    pub problem: Option<String>,
}

pub fn read_colors(p: &ColorParams, closed_m1: &[CtxBar], forming_m1: Option<&CtxBar>, now: i64, point: f64) -> Vec<ColorReading> {
    p.timeframes_min
        .iter()
        .map(|m| {
            let c = if p.use_forming { forming_candle(closed_m1, forming_m1, *m, now) } else { closed_candle(closed_m1, *m, now) };
            match c {
                Ok(c) => ColorReading { minutes: *m, color: Some(color_of(&c, p.min_body_points * point)), candle: Some(c), problem: None },
                Err(e) => ColorReading { minutes: *m, candle: None, color: None, problem: Some(e) },
            }
        })
        .collect()
}

#[derive(Default)]
pub struct M1M2Color {
    pub p: ColorParams,
    /// Why the last evaluation per symbol gave no signal (for the explanation of WAIT).
    last_wait: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl M1M2Color {
    pub fn new(p: ColorParams) -> Self {
        M1M2Color { p, last_wait: Default::default() }
    }

    fn wait(&self, symbol: &str, why: String) -> Option<TickSignal> {
        let mut m = self.last_wait.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() > 1_000 {
            m.clear();
        }
        m.insert(symbol.to_string(), why);
        None
    }
}

impl TickStrategy for M1M2Color {
    fn id(&self) -> &str {
        COLOR
    }
    fn name(&self) -> &str {
        "BASE M1/M2 COULEUR"
    }
    fn description(&self) -> &str {
        "Stratégie de base : bougie rouge = vendeurs dominants, verte = acheteurs dominants. M1 et M2 rouges en même temps → SELL ; vertes → BUY. Lit les bougies en formation (ou clôturées, au choix). Pas de stop individuel par défaut : sortie par take-profit et règles de sortie, protections globales du Risk Guardian toujours actives."
    }
    fn params(&self) -> serde_json::Value {
        serde_json::to_value(&self.p).unwrap_or_default()
    }
    fn set_params(&mut self, v: &serde_json::Value) -> Result<(), String> {
        let p: ColorParams = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        p.validate()?;
        self.p = p;
        Ok(())
    }
    fn no_individual_stop(&self) -> bool {
        self.p.exits.no_individual_stop
    }
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        let p = &self.p;
        let sym = f.symbol.as_str();
        if f.degraded {
            return self.wait(sym, "tick suspect ou après un trou : aucune entrée sur ce tick".into());
        }
        if !p.exits.spread_ok(f) {
            return self.wait(sym, format!("spread {:.1} pts > maximum {:.1} pts de la stratégie", f.spread_points, p.exits.max_spread_points));
        }
        if ctx.bars_tf != "M1" && !ctx.bars_tf.is_empty() {
            return self.wait(sym, format!("bougies de contexte {} au lieu de M1", ctx.bars_tf));
        }
        let Some(point) = point_of(f) else { return self.wait(sym, "taille du point inconnue (spread nul)".into()) };
        let readings = read_colors(p, ctx.bars.as_slice(), ctx.forming_m1.as_ref(), f.ts_ms, point);
        if let Some(r) = readings.iter().find(|r| r.color.is_none()) {
            return self.wait(sym, format!("M{} illisible : {}", r.minutes, r.problem.clone().unwrap_or_default()));
        }
        let summary = readings.iter().map(|r| format!("M{} {}", r.minutes, r.color.map(Color::label).unwrap_or("?"))).collect::<Vec<_>>().join(", ");
        if p.use_forming && p.min_elapsed_share > 0.0 {
            let shortest = *p.timeframes_min.iter().min()? as i64 * 60_000;
            let elapsed = f.ts_ms.rem_euclid(shortest) as f64 / shortest as f64;
            if elapsed < p.min_elapsed_share {
                return self.wait(sym, format!("{summary} — bougie trop jeune ({:.0} % écoulés < {:.0} %)", elapsed * 100.0, p.min_elapsed_share * 100.0));
            }
        }
        let first = readings[0].color?;
        if first == Color::Neutral {
            return self.wait(sym, format!("{summary} — corps trop petit, pas de couleur"));
        }
        if readings.iter().any(|r| r.color != Some(first)) {
            return self.wait(sym, format!("{summary} — couleurs différentes"));
        }
        let side = if first == Color::Green { Side::Buy } else { Side::Sell };
        if (side == Side::Buy && !p.allow_buy) || (side == Side::Sell && !p.allow_sell) {
            return self.wait(sym, format!("{summary} — sens {} désactivé dans les paramètres", if side == Side::Buy { "BUY" } else { "SELL" }));
        }
        let (tp, sl) = p.exits.distances(f);
        let bodies: Vec<f64> = readings.iter().filter_map(|r| r.candle.map(|c| (c.close - c.open) / point)).collect();
        let min_body = bodies.iter().map(|b| b.abs()).fold(f64::MAX, f64::min);
        let parts: Vec<String> = readings
            .iter()
            .map(|r| {
                let c = r.candle.expect("checked");
                format!("M{} {} (ouverture {}, actuel {}, corps {:+.1} pts)", r.minutes, r.color.expect("checked").label(), c.open, c.close, (c.close - c.open) / point)
            })
            .collect();
        let mut evidence: Vec<(String, f64)> = readings.iter().zip(&bodies).map(|(r, b)| (format!("body_m{}_points", r.minutes), *b)).collect();
        evidence.push(("spread_points".into(), f.spread_points));
        evidence.push(("forming".into(), if p.use_forming { 1.0 } else { 0.0 }));
        Some(TickSignal {
            strategy_id: COLOR.into(),
            side,
            // How clear the colours are compared with the spread: a strength, not a probability.
            strength: (0.35 + 0.05 * (min_body / f.spread_points.max(1.0))).clamp(0.0, 1.0),
            tp_points: tp,
            sl_points: sl,
            reason: format!(
                "{} : {} — {} {} en même temps{}",
                if side == Side::Buy { "BUY" } else { "SELL" },
                parts.join(" ; "),
                if p.use_forming { "bougies en formation" } else { "dernières bougies clôturées" },
                if side == Side::Buy { "vertes (acheteurs dominants)" } else { "rouges (vendeurs dominants)" },
                if p.exits.no_individual_stop { " ; pas de stop individuel (protections globales actives)" } else { "" }
            ),
            evidence,
            invalidation: format!("une des bougies {} change de couleur", p.timeframes_min.iter().map(|m| format!("M{m}")).collect::<Vec<_>>().join("/")),
        })
    }
    fn diagnostics(&self) -> Option<serde_json::Value> {
        let waits = self.last_wait.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Some(serde_json::json!({ "timeframes_min": self.p.timeframes_min, "use_forming": self.p.use_forming, "last_wait": waits }))
    }
    fn wait_reason(&self, symbol: &str) -> Option<String> {
        self.last_wait.lock().unwrap_or_else(|e| e.into_inner()).get(symbol).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(ts: i64, o: f64, c: f64) -> CtxBar {
        CtxBar { open_ts: ts, open: o, high: o.max(c), low: o.min(c), close: c }
    }

    const T0: i64 = 1_800_000_000_000; // a multiple of one hour

    fn feats(ts: i64, bid: f64) -> TickFeatures {
        TickFeatures { symbol: "EURUSD".into(), ts_ms: ts, bid, ask: bid + 0.00010, spread_points: 10.0, ..Default::default() }
    }

    fn ctx(closed: Vec<CtxBar>, forming: Option<CtxBar>) -> MarketContext {
        MarketContext { bars: std::sync::Arc::new(closed), bars_tf: "M1".into(), forming_m1: forming, ..Default::default() }
    }

    #[test]
    fn red_m1_and_red_m2_in_progress_give_sell_and_explain_it() {
        let s = M1M2Color::default();
        // Slot 10:00-10:02. 10:00 closed red; 10:01 in progress, red.
        let closed = vec![bar(T0 - 60_000, 1.1000, 1.1010), bar(T0, 1.1010, 1.1004)];
        let now = T0 + 60_000 + 30_000;
        let forming = bar(T0 + 60_000, 1.1004, 1.1001);
        let sig = s.evaluate(&feats(now, 1.1001), &ctx(closed.clone(), Some(forming))).expect("both red");
        assert_eq!(sig.side, Side::Sell);
        assert!(sig.reason.contains("M1 rouge") && sig.reason.contains("M2 rouge") && sig.reason.contains("en formation"), "{}", sig.reason);
        assert!(sig.reason.contains("pas de stop individuel"));
        assert!(s.no_individual_stop());
        assert!(sig.strength < 1.0);
        // M1 turns green while M2 stays red: no signal, and the WAIT says why.
        let forming = bar(T0 + 60_000, 1.1004, 1.1006);
        assert!(s.evaluate(&feats(now, 1.1006), &ctx(closed, Some(forming))).is_none());
        let why = s.wait_reason("EURUSD").unwrap();
        assert!(why.contains("M1 verte") && why.contains("M2 rouge") && why.contains("couleurs différentes"), "{why}");
    }

    #[test]
    fn green_m1_and_green_m2_give_buy() {
        let s = M1M2Color::default();
        // First minute of an M2 slot: M2 in progress == M1 in progress.
        let now = T0 + 120_000 + 10_000;
        let forming = bar(T0 + 120_000, 1.1000, 1.1003);
        let sig = s.evaluate(&feats(now, 1.1003), &ctx(vec![], Some(forming))).expect("both green");
        assert_eq!(sig.side, Side::Buy);
    }

    #[test]
    fn missing_data_doji_and_wide_spread_give_no_signal() {
        let s = M1M2Color::default();
        let now = T0 + 60_000 + 30_000;
        // The closed 10:00 minute is missing: M2 in progress cannot be known.
        let forming = bar(T0 + 60_000, 1.1004, 1.1001);
        assert!(s.evaluate(&feats(now, 1.1001), &ctx(vec![], Some(forming))).is_none());
        let r = read_colors(&s.p, &[], Some(&forming), now, 0.00001);
        assert!(r[1].problem.as_deref().unwrap().contains("trou de données"), "{r:?}");
        // No M1 in progress.
        assert!(s.evaluate(&feats(now, 1.1001), &ctx(vec![bar(T0, 1.1010, 1.1004)], None)).is_none());
        // Doji with a minimal body.
        let mut p = ColorParams { min_body_points: 5.0, ..Default::default() };
        let s2 = M1M2Color::new(p.clone());
        let closed = vec![bar(T0, 1.1010, 1.1004)];
        let tiny = bar(T0 + 60_000, 1.1004, 1.10038); // 0.2 pt
        assert!(s2.evaluate(&feats(now, 1.10038), &ctx(closed.clone(), Some(tiny))).is_none());
        // Spread above the strategy's maximum.
        p.min_body_points = 0.0;
        p.exits.max_spread_points = 5.0;
        let s3 = M1M2Color::new(p);
        assert!(s3.evaluate(&feats(now, 1.1001), &ctx(closed, Some(bar(T0 + 60_000, 1.1004, 1.1001)))).is_none());
    }

    #[test]
    fn closed_mode_reads_the_last_complete_slots_only() {
        let p = ColorParams { use_forming: false, ..Default::default() };
        let s = M1M2Color::new(p);
        // now = 10:02:30 -> last closed M1 = 10:01, last closed M2 = 10:00-10:02.
        let closed = vec![bar(T0, 1.1000, 1.1005), bar(T0 + 60_000, 1.1005, 1.1009)];
        let now = T0 + 150_000;
        let sig = s.evaluate(&feats(now, 1.1009), &ctx(closed.clone(), None)).expect("green closed");
        assert_eq!(sig.side, Side::Buy);
        assert!(sig.reason.contains("clôturées"));
        // A missing minute in the closed M2 slot: nothing.
        assert!(s.evaluate(&feats(now, 1.1009), &ctx(vec![closed[1]], None)).is_none());
    }

    #[test]
    fn parameters_are_validated() {
        let mut s = M1M2Color::default();
        assert!(s.set_params(&serde_json::json!({ "timeframes_min": [1, 7] })).is_err());
        assert!(s.set_params(&serde_json::json!({ "timeframes_min": [1, 1] })).is_err());
        assert!(s.set_params(&serde_json::json!({ "allow_buy": false, "allow_sell": false })).is_err());
        assert!(s.set_params(&serde_json::json!({ "min_elapsed_share": 1.5 })).is_err());
        assert!(s.set_params(&serde_json::json!({ "unknown": 1 })).is_err());
        assert!(s.set_params(&serde_json::json!({ "timeframes_min": [1, 2, 5], "use_forming": false, "min_body_points": 2.0 })).is_ok());
        assert_eq!(s.p.timeframes_min, vec![1, 2, 5]);
        assert!(s.no_individual_stop(), "no individual stop by default");
    }
}
