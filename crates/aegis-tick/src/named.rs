//! The named AEGIS strategies V1 to V6.
//!
//! | id | name | reads |
//! |---|---|---|
//! | `v1_base` | V1 BASE | EMA 8/21, RSI, momentum, regime (closed candles) + spread/volatility filters on ticks |
//! | `v2_tick_momentum` | V2 TICK MOMENTUM | ticks only: speed, frequency, acceleration, micro-volatility, persistence, spread variation, tick imbalance, bursts, noise filter, confirmation over N observations |
//! | `v3_pullback` | V3 PULLBACK | candle trend + tick counter-move that turns back in the trend direction |
//! | `v4_range` | V4 RANGE | candle consolidation + price at a boundary + tick turn towards the middle |
//! | `v5_trend` | V5 TREND | candle trend + multi-timeframe agreement + tick push in the trend direction |
//! | `v6_adaptive` | V6 ADAPTIVE | chooses ONE of V1–V5 from the regime, volatility, tick quality, spread and recent results, and explains the choice and the rejections |
//!
//! Each one only PROPOSES (side, distances, reasons, invalidation). Costs, risk, limits and the
//! authorisation to trade are decided elsewhere. Candle indicators are secondary context:
//! the tick strategies (V2) never wait for a candle to close, and the others decide on the
//! tick at which their conditions hold, reading the last CLOSED candles only.
//!
//! An "observation" is one evaluation of the strategy (the engine evaluates at most once per
//! `fusion.min_interval_ms`, 1 s by default).

use crate::features::TickFeatures;
use crate::fusion::MarketContext;
use crate::indic::{self, CandleRegime, RegimeParams};
use crate::strategies::{Exits, TickSignal, TickStrategy};
use aegis_types::Side;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;

pub const V1: &str = "v1_base";
pub const V2: &str = "v2_tick_momentum";
pub const V3: &str = "v3_pullback";
pub const V4: &str = "v4_range";
pub const V5: &str = "v5_trend";
pub const V6: &str = "v6_adaptive";

/// Price point size implied by the tick (spread in price / spread in points).
pub(crate) fn point_of(f: &TickFeatures) -> Option<f64> {
    let p = (f.ask - f.bid) / f.spread_points;
    (f.spread_points > 0.0 && p.is_finite() && p > 0.0).then_some(p)
}

fn side_of(s: f64) -> Side {
    if s >= 0.0 {
        Side::Buy
    } else {
        Side::Sell
    }
}

fn dir(side: Side) -> &'static str {
    match side {
        Side::Buy => "achat",
        Side::Sell => "vente",
    }
}

fn clamp01(x: f64) -> f64 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Consecutive-observation counter per symbol and direction.
#[derive(Default)]
pub(crate) struct Confirm {
    state: Mutex<HashMap<String, (i8, u32, i64)>>,
}

impl Confirm {
    /// Record one observation (`sign` = +1, −1, or 0 when the condition does not hold) and
    /// return how many consecutive observations agree. A gap longer than `max_gap_ms`
    /// restarts the count.
    pub(crate) fn observe(&self, symbol: &str, sign: i8, ts: i64, max_gap_ms: i64) -> u32 {
        let mut m = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let e = m.entry(symbol.to_string()).or_insert((0, 0, ts));
        if sign == 0 {
            *e = (0, 0, ts);
            return 0;
        }
        if e.0 == sign && ts - e.2 <= max_gap_ms && ts >= e.2 {
            e.1 += 1;
        } else {
            e.0 = sign;
            e.1 = 1;
        }
        e.2 = ts;
        e.1
    }
    fn snapshot(&self) -> serde_json::Value {
        let m = self.state.lock().unwrap_or_else(|e| e.into_inner());
        json!(m.iter().map(|(k, (s, n, ts))| (k.clone(), json!({ "sign": s, "count": n, "ts_ms": ts }))).collect::<serde_json::Map<_, _>>())
    }
}

macro_rules! params_impl {
    ($t:ty) => {
        fn params(&self) -> serde_json::Value {
            serde_json::to_value(&self.p).unwrap_or_default()
        }
        fn set_params(&mut self, v: &serde_json::Value) -> Result<(), String> {
            let p: $t = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            p.validate()?;
            self.p = p;
            Ok(())
        }
        fn no_individual_stop(&self) -> bool {
            self.p.exits.no_individual_stop
        }
    };
}

fn ok(v: f64, lo: f64, hi: f64) -> bool {
    v.is_finite() && v >= lo && v <= hi
}

// ================================================================== V1 BASE

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct V1Params {
    pub ema_fast: usize,
    pub ema_slow: usize,
    pub rsi_period: usize,
    /// BUY needs RSI within [rsi_buy_min, rsi_buy_max]; SELL within [rsi_sell_min, rsi_sell_max].
    pub rsi_buy_min: f64,
    pub rsi_buy_max: f64,
    pub rsi_sell_min: f64,
    pub rsi_sell_max: f64,
    /// Momentum = (close − close `momentum_bars` earlier) / ATR14; |momentum| must reach this.
    pub momentum_bars: usize,
    pub min_momentum_atr: f64,
    /// Regime filter: |EMA fast − EMA slow| / ATR must reach this (0 = no regime filter).
    pub min_ema_gap_atr: f64,
    /// Volatility filter on the 10 s tick micro-volatility, in points (0 = off).
    pub min_micro_vol_points: f64,
    pub max_micro_vol_points: f64,
    /// The 2 s tick velocity must not be against the signal (tick confirmation).
    pub tick_confirmation: bool,
    pub exits: Exits,
}

impl Default for V1Params {
    fn default() -> Self {
        V1Params {
            ema_fast: 8,
            ema_slow: 21,
            rsi_period: 14,
            rsi_buy_min: 50.0,
            rsi_buy_max: 70.0,
            rsi_sell_min: 30.0,
            rsi_sell_max: 50.0,
            momentum_bars: 5,
            min_momentum_atr: 0.3,
            min_ema_gap_atr: 0.1,
            min_micro_vol_points: 0.0,
            max_micro_vol_points: 0.0,
            tick_confirmation: true,
            exits: Exits { tp_min_points: 12.0, sl_to_tp: 1.2, ..Exits::default() },
        }
    }
}

impl V1Params {
    fn validate(&self) -> Result<(), String> {
        if self.ema_fast < 2 || self.ema_slow <= self.ema_fast || self.ema_slow > 400 || !(2..=200).contains(&self.rsi_period) {
            return Err("V1: EMA rapide ≥ 2, EMA lente > rapide (≤ 400), RSI 2..200".into());
        }
        if !(ok(self.rsi_buy_min, 0.0, 100.0) && ok(self.rsi_buy_max, 0.0, 100.0) && ok(self.rsi_sell_min, 0.0, 100.0) && ok(self.rsi_sell_max, 0.0, 100.0))
            || self.rsi_buy_min > self.rsi_buy_max
            || self.rsi_sell_min > self.rsi_sell_max
        {
            return Err("V1: bornes RSI incohérentes (min ≤ max, 0..100)".into());
        }
        if !(1..=200).contains(&self.momentum_bars) || !ok(self.min_momentum_atr, 0.0, 20.0) || !ok(self.min_ema_gap_atr, 0.0, 20.0) {
            return Err("V1: momentum ou régime invalides".into());
        }
        if !ok(self.min_micro_vol_points, 0.0, 1e6) || !ok(self.max_micro_vol_points, 0.0, 1e6) || (self.max_micro_vol_points > 0.0 && self.max_micro_vol_points < self.min_micro_vol_points) {
            return Err("V1: filtre de volatilité incohérent (max ≥ min, 0 = désactivé)".into());
        }
        self.exits.validate()
    }
}

#[derive(Default)]
pub struct V1Base {
    pub p: V1Params,
}

impl TickStrategy for V1Base {
    fn id(&self) -> &str {
        V1
    }
    fn name(&self) -> &str {
        "V1 BASE"
    }
    fn description(&self) -> &str {
        "Stratégie de référence : EMA 8/21, RSI, momentum et régime lus sur les bougies clôturées, filtres de spread et de volatilité sur les ticks, confirmation par la vitesse des ticks."
    }
    params_impl!(V1Params);
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        let p = &self.p;
        let bars = ctx.bars.as_slice();
        if f.degraded || !p.exits.spread_ok(f) {
            return None;
        }
        let fast = indic::ema(bars, p.ema_fast)?;
        let slow = indic::ema(bars, p.ema_slow)?;
        let rsi = indic::rsi(bars, p.rsi_period)?;
        let atr = indic::atr(bars, 14)?;
        let mom = indic::momentum_atr(bars, p.momentum_bars, 14)?;
        let gap = (fast - slow) / atr;
        let side = side_of(gap);
        let s = gap.signum();
        if gap.abs() < p.min_ema_gap_atr.max(1e-12) {
            return None;
        }
        let rsi_ok = match side {
            Side::Buy => rsi >= p.rsi_buy_min && rsi <= p.rsi_buy_max,
            Side::Sell => rsi >= p.rsi_sell_min && rsi <= p.rsi_sell_max,
        };
        if !rsi_ok || mom * s < p.min_momentum_atr {
            return None;
        }
        let mv = f.w(10_000).micro_volatility;
        if (p.min_micro_vol_points > 0.0 && mv < p.min_micro_vol_points) || (p.max_micro_vol_points > 0.0 && mv > p.max_micro_vol_points) {
            return None;
        }
        let v2 = f.w(2_000).velocity;
        if p.tick_confirmation && v2 * s < 0.0 {
            return None;
        }
        let (tp, sl) = p.exits.distances(f);
        Some(TickSignal {
            strategy_id: V1.into(),
            side,
            strength: clamp01(0.4 + (gap.abs() - p.min_ema_gap_atr) * 0.3 + (mom.abs() - p.min_momentum_atr) * 0.1),
            tp_points: tp,
            sl_points: sl,
            reason: format!(
                "{} : EMA{} {} EMA{} (écart {gap:+.2} ATR), RSI{} {rsi:.1}, momentum {} bougies {mom:+.2} ATR, vitesse ticks 2 s {v2:+.1} pts/s, spread {:.1} pts",
                dir(side),
                p.ema_fast,
                if s > 0.0 { ">" } else { "<" },
                p.ema_slow,
                p.rsi_period,
                p.momentum_bars,
                f.spread_points
            ),
            evidence: vec![("ema_gap_atr".into(), gap), ("rsi".into(), rsi), ("momentum_atr".into(), mom), ("velocity_2s".into(), v2), ("spread_points".into(), f.spread_points)],
            invalidation: format!("EMA{} repasse de l'autre côté de l'EMA{} ou le RSI sort de sa plage", p.ema_fast, p.ema_slow),
        })
    }
}

// ================================================================== V2 TICK MOMENTUM

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct V2Params {
    /// Window the movement is measured on (ms; the nearest configured window is used).
    pub window_ms: i64,
    /// |velocity| in points/s.
    pub min_velocity: f64,
    /// Tick frequency (ticks/s) in the window.
    pub min_frequency: f64,
    /// Acceleration in the direction of the move, points/s² (0 = any, negative = allows slowing).
    pub min_acceleration: f64,
    /// 10 s micro-volatility band, points (0 = off).
    pub min_micro_vol_points: f64,
    pub max_micro_vol_points: f64,
    /// Longest one-direction run / moves.
    pub min_persistence: f64,
    /// Noise filter: share of direction changes above this = noise.
    pub max_oscillation: f64,
    /// Spread variation filter: spread z-score above this = no trade.
    pub max_spread_z: f64,
    /// Tick-direction imbalance (up-ticks − down-ticks)/moves in the move's direction.
    /// This is a count of price changes, NOT buyer/seller volume (MT5 forex gives none).
    pub min_tick_imbalance: f64,
    /// Fast-move detection: 1 s frequency / long-window frequency (0 = off).
    pub min_burst: f64,
    /// The conditions must hold over this many consecutive observations.
    pub confirm_observations: u32,
    /// Two observations further apart than this do not count as consecutive (ms).
    pub confirm_max_gap_ms: i64,
    pub min_ticks: usize,
    pub exits: Exits,
}

impl Default for V2Params {
    fn default() -> Self {
        V2Params {
            window_ms: 2_000,
            min_velocity: 2.0,
            min_frequency: 2.0,
            min_acceleration: 0.0,
            min_micro_vol_points: 0.0,
            max_micro_vol_points: 0.0,
            min_persistence: 0.5,
            max_oscillation: 0.6,
            max_spread_z: 2.0,
            min_tick_imbalance: 0.3,
            min_burst: 0.0,
            confirm_observations: 2,
            confirm_max_gap_ms: 5_000,
            min_ticks: 6,
            exits: Exits::default(),
        }
    }
}

impl V2Params {
    fn validate(&self) -> Result<(), String> {
        if !(100..=120_000).contains(&self.window_ms) || !ok(self.min_velocity, 0.01, 1e6) || !ok(self.min_frequency, 0.0, 1e4) || !ok(self.min_acceleration, -1e6, 1e6) {
            return Err("V2: fenêtre 100 ms..120 s, vitesse > 0, fréquence ≥ 0".into());
        }
        if !ok(self.min_micro_vol_points, 0.0, 1e6) || !ok(self.max_micro_vol_points, 0.0, 1e6) || (self.max_micro_vol_points > 0.0 && self.max_micro_vol_points < self.min_micro_vol_points) {
            return Err("V2: bande de micro-volatilité incohérente (max ≥ min, 0 = désactivé)".into());
        }
        if !ok(self.min_persistence, 0.0, 1.0) || !ok(self.max_oscillation, 0.0, 1.0) || !ok(self.max_spread_z, 0.0, 50.0) || !ok(self.min_tick_imbalance, 0.0, 1.0) || !ok(self.min_burst, 0.0, 100.0) {
            return Err("V2: filtres invalides (persistance, oscillation, déséquilibre dans 0..1)".into());
        }
        if !(1..=100).contains(&self.confirm_observations) || !(100..=600_000).contains(&self.confirm_max_gap_ms) || self.min_ticks < 2 {
            return Err("V2: confirmation 1..100 observations, écart 100 ms..10 min, au moins 2 ticks".into());
        }
        self.exits.validate()
    }
}

#[derive(Default)]
pub struct V2TickMomentum {
    pub p: V2Params,
    confirm: Confirm,
}

impl V2TickMomentum {
    /// A V2 with these parameters (fresh confirmation state).
    pub fn with_params(p: V2Params) -> Self {
        V2TickMomentum { p, ..Default::default() }
    }

    /// Raw conditions at this instant: Ok(direction) or the first failing filter.
    pub fn conditions(&self, f: &TickFeatures) -> Result<f64, String> {
        let p = &self.p;
        let w = f.w(p.window_ms);
        if f.degraded {
            return Err("données dégradées (tick suspect ou trou)".into());
        }
        if !p.exits.spread_ok(f) {
            return Err(format!("spread {:.1} > {:.1} pts", f.spread_points, p.exits.max_spread_points));
        }
        if f.spread_z > p.max_spread_z {
            return Err(format!("spread en hausse anormale (z {:.1} > {:.1})", f.spread_z, p.max_spread_z));
        }
        if w.ticks < p.min_ticks {
            return Err(format!("{} ticks dans la fenêtre (minimum {})", w.ticks, p.min_ticks));
        }
        let s = w.velocity.signum();
        if w.velocity.abs() < p.min_velocity {
            return Err(format!("vitesse {:.2} < {:.2} pts/s", w.velocity.abs(), p.min_velocity));
        }
        if w.frequency < p.min_frequency {
            return Err(format!("fréquence {:.1} < {:.1} ticks/s", w.frequency, p.min_frequency));
        }
        if w.acceleration * s < p.min_acceleration {
            return Err(format!("perte de momentum : accélération {:+.1} pts/s² (minimum {:+.1})", w.acceleration * s, p.min_acceleration));
        }
        let mv = f.w(10_000).micro_volatility;
        if (p.min_micro_vol_points > 0.0 && mv < p.min_micro_vol_points) || (p.max_micro_vol_points > 0.0 && mv > p.max_micro_vol_points) {
            return Err(format!("micro-volatilité {mv:.2} pts hors bande"));
        }
        if w.persistence < p.min_persistence {
            return Err(format!("persistance {:.2} < {:.2}", w.persistence, p.min_persistence));
        }
        if w.oscillation > p.max_oscillation {
            return Err(format!("bruit : oscillation {:.2} > {:.2}", w.oscillation, p.max_oscillation));
        }
        if w.imbalance * s < p.min_tick_imbalance {
            return Err(format!("déséquilibre des ticks {:+.2} < {:.2}", w.imbalance * s, p.min_tick_imbalance));
        }
        if p.min_burst > 0.0 && f.burst < p.min_burst {
            return Err(format!("pas de mouvement brusque (rafale {:.2} < {:.2})", f.burst, p.min_burst));
        }
        Ok(s)
    }
}

impl TickStrategy for V2TickMomentum {
    fn id(&self) -> &str {
        V2
    }
    fn name(&self) -> &str {
        "V2 TICK MOMENTUM"
    }
    fn description(&self) -> &str {
        "Mouvements très courts lus uniquement sur les ticks : vitesse, fréquence, accélération, micro-volatilité, persistance, variation du spread, déséquilibre des ticks, rafales, filtre de bruit et confirmation sur plusieurs observations. N'attend aucune clôture de bougie."
    }
    params_impl!(V2Params);
    fn diagnostics(&self) -> Option<serde_json::Value> {
        Some(json!({ "confirmation": self.confirm.snapshot() }))
    }
    fn evaluate(&self, f: &TickFeatures, _ctx: &MarketContext) -> Option<TickSignal> {
        let p = &self.p;
        let s = match self.conditions(f) {
            Ok(s) => s,
            Err(_) => {
                self.confirm.observe(&f.symbol, 0, f.ts_ms, p.confirm_max_gap_ms);
                return None;
            }
        };
        let n = self.confirm.observe(&f.symbol, s as i8, f.ts_ms, p.confirm_max_gap_ms);
        if n < p.confirm_observations {
            return None;
        }
        let w = f.w(p.window_ms);
        let (tp, sl) = p.exits.distances(f);
        let side = side_of(s);
        Some(TickSignal {
            strategy_id: V2.into(),
            side,
            strength: clamp01(0.35 + (w.velocity.abs() / p.min_velocity - 1.0) * 0.2 + (n as f64 - p.confirm_observations as f64) * 0.05),
            tp_points: tp,
            sl_points: sl,
            reason: format!(
                "{} : vitesse {:+.1} pts/s, fréquence {:.1} ticks/s, accélération {:+.1}, persistance {:.2}, oscillation {:.2}, déséquilibre des ticks {:+.2}, confirmé sur {n} observation(s)",
                dir(side),
                w.velocity,
                w.frequency,
                w.acceleration,
                w.persistence,
                w.oscillation,
                w.imbalance
            ),
            evidence: vec![
                ("velocity".into(), w.velocity),
                ("frequency".into(), w.frequency),
                ("acceleration".into(), w.acceleration),
                ("persistence".into(), w.persistence),
                ("oscillation".into(), w.oscillation),
                ("tick_imbalance".into(), w.imbalance),
                ("spread_z".into(), f.spread_z),
                ("observations".into(), n as f64),
            ],
            invalidation: "la vitesse retombe sous le seuil, le mouvement ralentit (accélération contraire) ou le spread s'élargit".into(),
        })
    }
}

// ================================================================== V3 PULLBACK

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct V3Params {
    pub ema_fast: usize,
    pub ema_slow: usize,
    /// Trend = |EMA fast − EMA slow| / ATR at least this.
    pub min_trend_gap_atr: f64,
    /// Counter-move measured over this tick window (ms), in ATR.
    pub pullback_window_ms: i64,
    pub min_pullback_atr: f64,
    pub max_pullback_atr: f64,
    /// Resumption: 500 ms velocity back in the trend direction, points/s.
    pub min_resume_velocity: f64,
    pub exits: Exits,
}

impl Default for V3Params {
    fn default() -> Self {
        V3Params {
            ema_fast: 8,
            ema_slow: 21,
            min_trend_gap_atr: 0.3,
            pullback_window_ms: 10_000,
            min_pullback_atr: 0.15,
            max_pullback_atr: 1.5,
            min_resume_velocity: 1.0,
            exits: Exits { tp_min_points: 10.0, ..Exits::default() },
        }
    }
}

impl V3Params {
    fn validate(&self) -> Result<(), String> {
        if self.ema_fast < 2 || self.ema_slow <= self.ema_fast || self.ema_slow > 400 || !ok(self.min_trend_gap_atr, 0.0, 20.0) {
            return Err("V3: EMA ou seuil de tendance invalides".into());
        }
        if !(500..=300_000).contains(&self.pullback_window_ms) || !ok(self.min_pullback_atr, 0.0, 20.0) || !ok(self.max_pullback_atr, 0.0, 50.0) || self.max_pullback_atr <= self.min_pullback_atr {
            return Err("V3: correction min < max, fenêtre 0,5..300 s".into());
        }
        if !ok(self.min_resume_velocity, 0.0, 1e6) {
            return Err("V3: vitesse de reprise invalide".into());
        }
        self.exits.validate()
    }
}

#[derive(Default)]
pub struct V3Pullback {
    pub p: V3Params,
}

impl TickStrategy for V3Pullback {
    fn id(&self) -> &str {
        V3
    }
    fn name(&self) -> &str {
        "V3 PULLBACK"
    }
    fn description(&self) -> &str {
        "Correction dans une dynamique existante : tendance des bougies (EMA), recul des ticks contre la tendance mesuré en ATR, puis reprise de la vitesse des ticks dans le sens de la tendance."
    }
    params_impl!(V3Params);
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        let p = &self.p;
        let bars = ctx.bars.as_slice();
        if f.degraded || !p.exits.spread_ok(f) {
            return None;
        }
        let point = point_of(f)?;
        let gap = (indic::ema(bars, p.ema_fast)? - indic::ema(bars, p.ema_slow)?) / indic::atr(bars, 14)?;
        let atr_pts = indic::atr(bars, 14)? / point;
        if gap.abs() < p.min_trend_gap_atr {
            return None;
        }
        let s = gap.signum();
        let pull = -f.w(p.pullback_window_ms).displacement * s / atr_pts;
        let resume = f.w(500).velocity * s;
        if pull < p.min_pullback_atr || pull > p.max_pullback_atr || resume < p.min_resume_velocity {
            return None;
        }
        let (tp, sl) = p.exits.distances(f);
        let side = side_of(s);
        Some(TickSignal {
            strategy_id: V3.into(),
            side,
            strength: clamp01(0.4 + (gap.abs() - p.min_trend_gap_atr) * 0.2 + (resume / p.min_resume_velocity.max(0.1) - 1.0) * 0.1),
            tp_points: tp,
            sl_points: sl,
            reason: format!("{} : tendance (écart EMA {gap:+.2} ATR), correction de {pull:.2} ATR sur {} ms, reprise {resume:+.1} pts/s", dir(side), p.pullback_window_ms),
            evidence: vec![("trend_gap_atr".into(), gap), ("pullback_atr".into(), pull), ("resume_velocity".into(), resume)],
            invalidation: format!("la correction dépasse {:.2} ATR ou la tendance des EMA s'inverse", p.max_pullback_atr),
        })
    }
}

// ================================================================== V4 RANGE

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct V4Params {
    pub ema_fast: usize,
    pub ema_slow: usize,
    /// Consolidation: |EMA gap| / ATR below this…
    pub max_trend_gap_atr: f64,
    /// …and (high − low of `range_bars`) / ATR below this.
    pub range_bars: usize,
    pub max_range_width_atr: f64,
    pub min_range_width_atr: f64,
    /// Price in the lower (BUY) / upper (SELL) share of the range.
    pub edge_share: f64,
    /// 2 s tick velocity towards the middle, points/s.
    pub min_turn_velocity: f64,
    /// Stop beyond the boundary by this share of the ATR.
    pub sl_buffer_atr: f64,
    pub exits: Exits,
}

impl Default for V4Params {
    fn default() -> Self {
        V4Params {
            ema_fast: 8,
            ema_slow: 21,
            max_trend_gap_atr: 0.2,
            range_bars: 30,
            max_range_width_atr: 8.0,
            min_range_width_atr: 2.0,
            edge_share: 0.2,
            min_turn_velocity: 0.5,
            sl_buffer_atr: 0.5,
            exits: Exits::default(),
        }
    }
}

impl V4Params {
    fn validate(&self) -> Result<(), String> {
        if self.ema_fast < 2 || self.ema_slow <= self.ema_fast || self.ema_slow > 400 || !ok(self.max_trend_gap_atr, 0.0, 20.0) || !(5..=400).contains(&self.range_bars) {
            return Err("V4: EMA, écart ou nombre de bougies invalides".into());
        }
        if !ok(self.min_range_width_atr, 0.0, 100.0) || !ok(self.max_range_width_atr, 0.1, 100.0) || self.min_range_width_atr >= self.max_range_width_atr {
            return Err("V4: largeur de range min < max".into());
        }
        if !ok(self.edge_share, 0.01, 0.5) || !ok(self.min_turn_velocity, 0.0, 1e6) || !ok(self.sl_buffer_atr, 0.0, 10.0) {
            return Err("V4: bord 0,01..0,5, vitesse ≥ 0, marge du stop 0..10 ATR".into());
        }
        self.exits.validate()
    }
}

#[derive(Default)]
pub struct V4Range {
    pub p: V4Params,
}

impl TickStrategy for V4Range {
    fn id(&self) -> &str {
        V4
    }
    fn name(&self) -> &str {
        "V4 RANGE"
    }
    fn description(&self) -> &str {
        "Consolidation entre deux limites (bougies) : achat près du bas, vente près du haut, quand les ticks repartent vers le milieu. Cible = milieu du range, stop au-delà de la limite."
    }
    params_impl!(V4Params);
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        let p = &self.p;
        let bars = ctx.bars.as_slice();
        if f.degraded || !p.exits.spread_ok(f) {
            return None;
        }
        let point = point_of(f)?;
        let atr = indic::atr(bars, 14)?;
        let gap = (indic::ema(bars, p.ema_fast)? - indic::ema(bars, p.ema_slow)?) / atr;
        let (hi, lo) = indic::range(bars, p.range_bars)?;
        let width = (hi - lo) / atr;
        if gap.abs() > p.max_trend_gap_atr || width > p.max_range_width_atr || width < p.min_range_width_atr {
            return None;
        }
        let mid = (f.bid + f.ask) / 2.0;
        let pos = (mid - lo) / (hi - lo);
        let v = f.w(2_000).velocity;
        let side = if pos <= p.edge_share && v >= p.min_turn_velocity {
            Side::Buy
        } else if pos >= 1.0 - p.edge_share && -v >= p.min_turn_velocity {
            Side::Sell
        } else {
            return None;
        };
        let middle = (hi + lo) / 2.0;
        let (entry, boundary) = match side {
            Side::Buy => (f.ask, lo - p.sl_buffer_atr * atr),
            Side::Sell => (f.bid, hi + p.sl_buffer_atr * atr),
        };
        let tp = ((middle - entry).abs() / point).max(p.exits.tp_min_points);
        let sl = ((entry - boundary).abs() / point).max(p.exits.sl_min_points);
        Some(TickSignal {
            strategy_id: V4.into(),
            side,
            strength: clamp01(0.4 + (p.edge_share - pos.min(1.0 - pos)).max(0.0) * 2.0),
            tp_points: tp,
            sl_points: sl,
            reason: format!(
                "{} : range de {} bougies ({width:.1} ATR, écart EMA {gap:+.2} ATR), prix à {:.0} % du range, ticks repartent vers le milieu ({v:+.1} pts/s)",
                dir(side),
                p.range_bars,
                pos * 100.0
            ),
            evidence: vec![("range_width_atr".into(), width), ("range_position".into(), pos), ("ema_gap_atr".into(), gap), ("velocity_2s".into(), v)],
            invalidation: "clôture au-delà de la limite du range (cassure) ou apparition d'une tendance".into(),
        })
    }
}

// ================================================================== V5 TREND

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct V5Params {
    pub ema_fast: usize,
    pub ema_slow: usize,
    pub min_trend_gap_atr: f64,
    /// The slow EMA must rise (BUY) / fall (SELL) over the last candle.
    pub require_slope: bool,
    /// Multi-timeframe context (M1..H1) must agree with at least this strength (0 = off).
    pub min_mtf_agreement: f64,
    /// 10 s tick velocity in the trend direction, points/s.
    pub min_velocity: f64,
    pub exits: Exits,
}

impl Default for V5Params {
    fn default() -> Self {
        V5Params {
            ema_fast: 21,
            ema_slow: 50,
            min_trend_gap_atr: 0.4,
            require_slope: true,
            min_mtf_agreement: 0.4,
            min_velocity: 0.5,
            exits: Exits { tp_min_points: 15.0, tp_vol_mult: 1.0, sl_to_tp: 1.0, ..Exits::default() },
        }
    }
}

impl V5Params {
    fn validate(&self) -> Result<(), String> {
        if self.ema_fast < 2 || self.ema_slow <= self.ema_fast || self.ema_slow > 400 || !ok(self.min_trend_gap_atr, 0.0, 20.0) {
            return Err("V5: EMA ou seuil de tendance invalides".into());
        }
        if !ok(self.min_mtf_agreement, 0.0, 1.0) || !ok(self.min_velocity, 0.0, 1e6) {
            return Err("V5: accord multi-unités 0..1, vitesse ≥ 0".into());
        }
        self.exits.validate()
    }
}

#[derive(Default)]
pub struct V5Trend {
    pub p: V5Params,
}

impl TickStrategy for V5Trend {
    fn id(&self) -> &str {
        V5
    }
    fn name(&self) -> &str {
        "V5 TREND"
    }
    fn description(&self) -> &str {
        "Suivi de tendance : EMA lente orientée, écart EMA en ATR, accord du contexte multi-unités (M1..H1) et poussée des ticks dans le sens de la tendance."
    }
    params_impl!(V5Params);
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        let p = &self.p;
        let bars = ctx.bars.as_slice();
        if f.degraded || !p.exits.spread_ok(f) {
            return None;
        }
        let atr = indic::atr(bars, 14)?;
        let fast = indic::ema(bars, p.ema_fast)?;
        let (slow_prev, slow) = indic::ema_last_two(bars, p.ema_slow)?;
        let gap = (fast - slow) / atr;
        if gap.abs() < p.min_trend_gap_atr {
            return None;
        }
        let s = gap.signum();
        let side = side_of(s);
        if p.require_slope && (slow - slow_prev) * s <= 0.0 {
            return None;
        }
        let mtf = ctx.mtf_bias.map(|(b, st)| if b == side { st } else { -st }).unwrap_or(0.0);
        if p.min_mtf_agreement > 0.0 && mtf < p.min_mtf_agreement {
            return None;
        }
        let v = f.w(10_000).velocity * s;
        if v < p.min_velocity {
            return None;
        }
        let (tp, sl) = p.exits.distances(f);
        Some(TickSignal {
            strategy_id: V5.into(),
            side,
            strength: clamp01(0.4 + (gap.abs() - p.min_trend_gap_atr) * 0.2 + mtf.max(0.0) * 0.2),
            tp_points: tp,
            sl_points: sl,
            reason: format!(
                "{} : tendance EMA{}/EMA{} {gap:+.2} ATR, EMA lente orientée, contexte multi-unités {mtf:+.2} ({}), poussée des ticks {v:+.1} pts/s",
                dir(side),
                p.ema_fast,
                p.ema_slow,
                if ctx.mtf_summary.is_empty() { "—" } else { ctx.mtf_summary.as_str() }
            ),
            evidence: vec![("trend_gap_atr".into(), gap), ("mtf_agreement".into(), mtf), ("velocity_10s".into(), v)],
            invalidation: format!("l'EMA{} repasse l'EMA{} ou le contexte multi-unités s'inverse", p.ema_fast, p.ema_slow),
        })
    }
}

// ================================================================== V6 ADAPTIVE

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct V6Params {
    pub regime: RegimeParams,
    /// Strategies V6 may choose from (subset of v1..v5).
    pub candidates: Vec<String>,
    /// No choice when the spread z-score exceeds this.
    pub max_spread_z: f64,
    /// No choice when the tick activity is "dormant".
    pub refuse_dormant: bool,
    /// A candidate whose recent results (≥ `min_recent_trades`) are net negative is set aside.
    pub min_recent_trades: u32,
    pub v1: V1Params,
    pub v2: V2Params,
    pub v3: V3Params,
    pub v4: V4Params,
    pub v5: V5Params,
}

impl Default for V6Params {
    fn default() -> Self {
        V6Params {
            regime: RegimeParams::default(),
            candidates: [V1, V2, V3, V4, V5].map(String::from).to_vec(),
            max_spread_z: 2.5,
            refuse_dormant: true,
            min_recent_trades: 10,
            v1: V1Params::default(),
            v2: V2Params::default(),
            v3: V3Params::default(),
            v4: V4Params::default(),
            v5: V5Params::default(),
        }
    }
}

impl V6Params {
    fn validate(&self) -> Result<(), String> {
        self.regime.validate()?;
        if self.candidates.is_empty() || self.candidates.iter().any(|c| ![V1, V2, V3, V4, V5].contains(&c.as_str())) {
            return Err("V6: candidats parmi v1_base, v2_tick_momentum, v3_pullback, v4_range, v5_trend".into());
        }
        if !ok(self.max_spread_z, 0.0, 50.0) || self.min_recent_trades > 10_000 {
            return Err("V6: filtre de spread ou seuil de résultats invalides".into());
        }
        self.v1.validate()?;
        self.v2.validate()?;
        self.v3.validate()?;
        self.v4.validate()?;
        self.v5.validate()
    }
}

/// Why V6 chose what it chose, at one instant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    pub ts_ms: i64,
    pub symbol: String,
    pub regime: CandleRegime,
    pub regime_label: String,
    pub regime_detail: String,
    /// Chosen strategy (None = nothing suitable: WAIT).
    pub chosen: Option<String>,
    pub why_chosen: String,
    /// (strategy, reason it was set aside).
    pub rejected: Vec<(String, String)>,
    /// The chosen strategy produced a signal on this observation.
    pub signalled: bool,
}

/// Recent results per strategy given by the engine: id → (trades, net).
type Recent = HashMap<String, (u32, f64)>;

pub struct V6Adaptive {
    pub p: V6Params,
    subs: Vec<Box<dyn TickStrategy>>,
    recent: Mutex<Recent>,
    last: Mutex<HashMap<String, Selection>>,
}

impl Default for V6Adaptive {
    fn default() -> Self {
        let mut s = V6Adaptive { p: V6Params::default(), subs: Vec::new(), recent: Mutex::default(), last: Mutex::default() };
        s.rebuild();
        s
    }
}

impl V6Adaptive {
    fn rebuild(&mut self) {
        self.subs = vec![
            Box::new(V1Base { p: self.p.v1.clone() }),
            Box::new(V2TickMomentum { p: self.p.v2.clone(), ..Default::default() }),
            Box::new(V3Pullback { p: self.p.v3.clone() }),
            Box::new(V4Range { p: self.p.v4.clone() }),
            Box::new(V5Trend { p: self.p.v5.clone() }),
        ];
    }

    /// Preference order of the candidates for a regime.
    pub fn preference(regime: CandleRegime) -> &'static [&'static str] {
        match regime {
            CandleRegime::TrendUp | CandleRegime::TrendDown => &[V5, V3, V1, V2],
            CandleRegime::Range => &[V4, V2],
            CandleRegime::HighVolatility => &[V2],
            CandleRegime::Unknown => &[V1, V2],
        }
    }

    /// Choose a strategy for this instant (pure; does not evaluate it).
    pub fn select(&self, f: &TickFeatures, ctx: &MarketContext) -> Selection {
        let (regime, detail) = indic::classify(ctx.bars.as_slice(), &self.p.regime);
        let mut rejected = Vec::new();
        let pref = Self::preference(regime);
        for id in [V1, V2, V3, V4, V5] {
            if !self.p.candidates.iter().any(|c| c == id) {
                rejected.push((id.to_string(), "non retenue dans les candidats configurés".to_string()));
            } else if !pref.contains(&id) {
                rejected.push((id.to_string(), format!("inadaptée au régime « {} »", regime.label())));
            }
        }
        let global = if f.degraded {
            Some("qualité des ticks insuffisante (tick suspect ou trou)".to_string())
        } else if self.p.refuse_dormant && f.activity == "dormant" {
            Some("marché dormant (fréquence des ticks trop faible)".to_string())
        } else if f.spread_z > self.p.max_spread_z {
            Some(format!("spread anormal (z {:.1} > {:.1})", f.spread_z, self.p.max_spread_z))
        } else {
            None
        };
        let recent = self.recent.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut chosen = None;
        let mut why = String::new();
        for id in pref.iter().filter(|id| self.p.candidates.iter().any(|c| c == **id)) {
            if let Some(g) = &global {
                rejected.push((id.to_string(), g.clone()));
                continue;
            }
            if let Some((n, net)) = recent.get(*id) {
                if *n >= self.p.min_recent_trades && *net < 0.0 {
                    rejected.push((id.to_string(), format!("résultats récents négatifs ({n} transactions, net {net:+.2})")));
                    continue;
                }
            }
            if chosen.is_none() {
                chosen = Some(id.to_string());
                let res = recent.get(*id).map(|(n, net)| format!("; résultats récents {n} transactions, net {net:+.2}")).unwrap_or_else(|| "; aucun résultat récent connu".into());
                why = format!("première stratégie adaptée au régime « {} » dans l'ordre de préférence{res}", regime.label());
            } else {
                rejected.push((id.to_string(), format!("adaptée mais moins prioritaire que {}", chosen.as_deref().unwrap_or("-"))));
            }
        }
        if chosen.is_none() && why.is_empty() {
            why = global.unwrap_or_else(|| "aucune stratégie candidate adaptée".into());
        }
        Selection { ts_ms: f.ts_ms, symbol: f.symbol.clone(), regime, regime_label: regime.label().into(), regime_detail: detail, chosen, why_chosen: why, rejected, signalled: false }
    }
}

impl TickStrategy for V6Adaptive {
    fn id(&self) -> &str {
        V6
    }
    fn name(&self) -> &str {
        "V6 ADAPTIVE"
    }
    fn description(&self) -> &str {
        "Moteur adaptatif : choisit UNE stratégie parmi V1 à V5 selon le régime des bougies, la volatilité, la qualité des ticks, le spread et les résultats récents, et explique le choix et les rejets. Ne modifie jamais les paramètres des stratégies."
    }
    fn params(&self) -> serde_json::Value {
        serde_json::to_value(&self.p).unwrap_or_default()
    }
    fn set_params(&mut self, v: &serde_json::Value) -> Result<(), String> {
        let p: V6Params = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        p.validate()?;
        self.p = p;
        self.rebuild();
        Ok(())
    }
    fn no_individual_stop(&self) -> bool {
        self.subs.iter().any(|s| s.no_individual_stop())
    }
    fn diagnostics(&self) -> Option<serde_json::Value> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        Some(json!({ "selections": last.values().collect::<Vec<_>>(), "recent": *self.recent.lock().unwrap_or_else(|e| e.into_inner()) }))
    }
    fn feedback(&self, v: &serde_json::Value) {
        if let Ok(r) = serde_json::from_value::<Recent>(v.clone()) {
            *self.recent.lock().unwrap_or_else(|e| e.into_inner()) = r;
        }
    }
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        let mut sel = self.select(f, ctx);
        let sig = sel.chosen.as_ref().and_then(|id| self.subs.iter().find(|s| s.id() == id)).and_then(|s| s.evaluate(f, ctx));
        sel.signalled = sig.is_some();
        // Keep V2's confirmation counters running even when it is not the chosen one, so a
        // switch to V2 does not start from an old count.
        if sel.chosen.as_deref() != Some(V2) {
            if let Some(v2) = self.subs.iter().find(|s| s.id() == V2) {
                let _ = v2.evaluate(f, ctx);
            }
        }
        let chosen = sel.chosen.clone();
        let label = format!("régime {} → {}", sel.regime_label, chosen.as_deref().unwrap_or("aucune"));
        self.last.lock().unwrap_or_else(|e| e.into_inner()).insert(f.symbol.clone(), sel);
        let mut s = sig?;
        s.reason = format!("[V6 {label}] {}", s.reason);
        s.evidence.push(("v6_choice".into(), [V1, V2, V3, V4, V5].iter().position(|x| Some(*x) == chosen.as_deref()).map(|i| i as f64 + 1.0).unwrap_or(0.0)));
        s.strategy_id = V6.into();
        Some(s)
    }
}

/// The named strategies with their default parameters: V1–V6, then the user's base
/// strategy BASE M1/M2 COULEUR ([`crate::color`]).
pub fn named_strategies() -> Vec<Box<dyn TickStrategy>> {
    vec![
        Box::<V1Base>::default(),
        Box::<V2TickMomentum>::default(),
        Box::<V3Pullback>::default(),
        Box::<V4Range>::default(),
        Box::<V5Trend>::default(),
        Box::<V6Adaptive>::default(),
        Box::<crate::color::M1M2Color>::default(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{FeatureConfig, TickWindows};
    use crate::indic::CtxBar;
    use crate::RichTick;
    use std::sync::Arc;

    const PT: f64 = 0.00001;

    /// Ticks moving by `step_pts` points every `every_ms`, ending at `end_mid` (in price).
    fn feats(symbol: &str, start_ms: i64, n: usize, every_ms: i64, end_mid: f64, step_pts: f64) -> TickFeatures {
        let mut ws = TickWindows::new(FeatureConfig::default(), PT);
        for i in 0..n {
            let mid = end_mid - (n - 1 - i) as f64 * step_pts * PT;
            let bid = mid - PT;
            ws.push(&RichTick::basic(start_ms + i as i64 * every_ms, bid, bid + 2.0 * PT));
        }
        let mut f = ws.features().unwrap();
        f.symbol = symbol.into();
        f
    }

    fn bars(closes: &[f64]) -> Arc<Vec<CtxBar>> {
        let mut prev = closes[0];
        Arc::new(
            closes
                .iter()
                .enumerate()
                .map(|(i, &c)| {
                    let b = CtxBar { open_ts: i as i64 * 60_000, open: prev, high: c.max(prev) + 0.00005, low: c.min(prev) - 0.00005, close: c };
                    prev = c;
                    b
                })
                .collect(),
        )
    }

    fn uptrend() -> Arc<Vec<CtxBar>> {
        // Up 3, up 3, down 4 (×0.0001): a real uptrend with an RSI around 60, not 100.
        let mut c = vec![1.1];
        for i in 1..120 {
            let last = c[i - 1];
            c.push(last + [0.0003, 0.0003, -0.0004][i % 3]);
        }
        bars(&c)
    }

    #[test]
    fn six_named_strategies_round_trip_and_refuse_bad_params() {
        let all = named_strategies();
        let ids: Vec<&str> = all.iter().map(|s| s.id()).collect();
        assert_eq!(ids, vec![V1, V2, V3, V4, V5, V6, crate::color::COLOR]);
        for s in &all {
            let mut b = crate::strategies::build_tick_strategy(s.id(), &s.params()).unwrap();
            assert_eq!(b.params(), s.params());
            assert!(b.set_params(&json!({ "nope": 1 })).is_err(), "{}: unknown field refused", s.id());
        }
        assert!(crate::strategies::build_tick_strategy(V1, &json!({ "ema_fast": 21, "ema_slow": 8 })).is_err());
        assert!(crate::strategies::build_tick_strategy(V1, &json!({ "rsi_buy_min": 80, "rsi_buy_max": 70 })).is_err());
        assert!(crate::strategies::build_tick_strategy(V2, &json!({ "confirm_observations": 0 })).is_err());
        assert!(crate::strategies::build_tick_strategy(V6, &json!({ "candidates": ["tick_momentum"] })).is_err());
    }

    #[test]
    fn v1_needs_closed_candles_and_explains_its_signal() {
        // The fixture's 5-candle momentum is +0.23 ATR: threshold lowered to 0.1 for the test.
        let v1 = V1Base { p: V1Params { min_momentum_atr: 0.1, ..Default::default() } };
        let f = feats("EURUSD", 1_000_000, 40, 100, 1.1120, 0.5);
        // No candle history: no signal (never a made-up indicator).
        assert!(v1.evaluate(&f, &MarketContext::default()).is_none());
        let ctx = MarketContext { bars: uptrend(), ..Default::default() };
        let s = v1.evaluate(&f, &ctx).expect("uptrend + rising ticks = BUY");
        assert_eq!(s.side, Side::Buy);
        assert!(s.reason.contains("EMA8 > EMA21") && s.reason.contains("RSI14"), "{}", s.reason);
        // Ticks falling hard against the candle trend: tick confirmation refuses.
        let down = feats("EURUSD", 1_000_000, 40, 100, 1.1120, -0.5);
        assert!(v1.evaluate(&down, &ctx).is_none());
        // Spread above the configured maximum: refused.
        let mut wide = f.clone();
        wide.spread_points = 99.0;
        assert!(v1.evaluate(&wide, &ctx).is_none());
    }

    #[test]
    fn v2_waits_for_confirmation_over_observations_per_symbol() {
        let v2 = V2TickMomentum::default();
        let ctx = MarketContext::default();
        // Fast, persistent up-move: 1 point every 100 ms = 10 pts/s, 10 ticks/s.
        let f1 = feats("EURUSD", 1_000_000, 60, 100, 1.1, 1.0);
        assert!(v2.conditions(&f1).is_ok(), "{:?}", v2.conditions(&f1));
        assert!(v2.evaluate(&f1, &ctx).is_none(), "first observation: not confirmed yet");
        // Another symbol does not share the counter.
        let other = feats("GBPUSD", 1_000_000, 60, 100, 1.3, 1.0);
        assert!(v2.evaluate(&other, &ctx).is_none());
        let mut f2 = f1.clone();
        f2.ts_ms += 1_000;
        let s = v2.evaluate(&f2, &ctx).expect("second consecutive observation confirms");
        assert_eq!(s.side, Side::Buy);
        assert!(s.reason.contains("confirmé sur 2 observation"), "{}", s.reason);
        // A failing observation resets the count.
        let mut quiet = feats("EURUSD", 1_000_000, 60, 100, 1.1, 0.0);
        quiet.ts_ms = f2.ts_ms + 1_000;
        assert!(v2.evaluate(&quiet, &ctx).is_none());
        let mut f3 = f1.clone();
        f3.ts_ms = quiet.ts_ms + 1_000;
        assert!(v2.evaluate(&f3, &ctx).is_none(), "count restarted after the quiet observation");
        // Noise: alternating ticks never pass.
        let mut ws = TickWindows::new(FeatureConfig::default(), PT);
        for i in 0..60 {
            let bid = 1.1 + if i % 2 == 0 { 3.0 * PT } else { 0.0 };
            ws.push(&RichTick::basic(1_000_000 + i * 100, bid, bid + 2.0 * PT));
        }
        let noise = ws.features().unwrap();
        assert!(v2.conditions(&noise).is_err());
    }

    #[test]
    fn v4_buys_at_the_bottom_of_a_range_and_targets_the_middle() {
        let osc: Vec<f64> = (0..80).map(|i| 1.1 + [0.0, 2.0, 4.0, 6.0, 8.0, 6.0, 4.0, 2.0][i % 8] * 0.0001).collect();
        let ctx = MarketContext { bars: bars(&osc), ..Default::default() };
        let v4 = V4Range::default();
        // Price near the low (1.1) and ticks turning up.
        let f = feats("EURUSD", 1_000_000, 40, 100, 1.10002, 0.3);
        let s = v4.evaluate(&f, &ctx).expect("bottom of range + turn up = BUY");
        assert_eq!(s.side, Side::Buy);
        // Target ≈ distance to the middle (1.1004) in points.
        assert!(s.tp_points > 30.0 && s.tp_points < 50.0, "tp {}", s.tp_points);
        // A trending history is not a range.
        let ctx_trend = MarketContext { bars: uptrend(), ..Default::default() };
        assert!(v4.evaluate(&f, &ctx_trend).is_none());
    }

    #[test]
    fn v6_chooses_by_regime_explains_rejections_and_sets_aside_losers() {
        let v6 = V6Adaptive::default();
        let f = feats("EURUSD", 1_000_000, 40, 100, 1.1120, 0.5);
        let ctx = MarketContext { bars: uptrend(), ..Default::default() };
        let sel = v6.select(&f, &ctx);
        assert_eq!(sel.regime, CandleRegime::TrendUp);
        assert_eq!(sel.chosen.as_deref(), Some(V5));
        assert!(sel.rejected.iter().any(|(id, why)| id == V4 && why.contains("inadaptée")), "{:?}", sel.rejected);
        // Recent results of V5 are negative: V3 is chosen instead, and V5's rejection says why.
        v6.feedback(&json!({ "v5_trend": [12, -3.5] }));
        let sel = v6.select(&f, &ctx);
        assert_eq!(sel.chosen.as_deref(), Some(V3));
        assert!(sel.rejected.iter().any(|(id, why)| id == V5 && why.contains("négatifs")));
        // Degraded ticks: nothing is chosen.
        let mut bad = f.clone();
        bad.degraded = true;
        assert!(v6.select(&bad, &ctx).chosen.is_none());
        // No history: unknown regime, V1 preferred.
        let sel = v6.select(&f, &MarketContext::default());
        assert_eq!((sel.regime, sel.chosen.as_deref()), (CandleRegime::Unknown, Some(V1)));
        // The choice is kept for display after an evaluation.
        let _ = v6.evaluate(&f, &ctx);
        let d = v6.diagnostics().unwrap();
        assert_eq!(d["selections"][0]["symbol"], "EURUSD");
    }
}
