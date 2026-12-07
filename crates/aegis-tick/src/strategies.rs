//! Tick strategies. Each reads [`TickFeatures`] (and the market context) and either
//! stays silent or proposes a side with distances in points and an explanation.
//! A strategy proposes; it never decides: fusion, risk and validation do.

use crate::features::TickFeatures;
use crate::fusion::MarketContext;
use aegis_types::Side;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickSignal {
    pub strategy_id: String,
    pub side: Side,
    /// Signal strength in [0, 1] (how far beyond the thresholds), not a probability.
    pub strength: f64,
    pub tp_points: f64,
    pub sl_points: f64,
    pub reason: String,
    pub evidence: Vec<(String, f64)>,
    /// What would prove the idea wrong.
    pub invalidation: String,
}

pub trait TickStrategy: Send + Sync {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn params(&self) -> serde_json::Value;
    /// Replace parameters; refused when invalid (the old ones stay).
    fn set_params(&mut self, v: &serde_json::Value) -> Result<(), String>;
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal>;
    /// The strategy places no individual stop-loss of its own (HIGH RISK option). The engine
    /// still puts the Risk Guardian's emergency stop at the broker: it is never disabled.
    fn no_individual_stop(&self) -> bool {
        false
    }
    /// Internal state worth showing (V6 selection, confirmation counters), per symbol.
    fn diagnostics(&self) -> Option<serde_json::Value> {
        None
    }
    /// Feedback from the engine (recent results per strategy, for V6). Ignored by default.
    fn feedback(&self, _v: &serde_json::Value) {}
    /// Why the last evaluation on `symbol` gave no signal, when the strategy can say it
    /// precisely (shown instead of the generic "conditions not met").
    fn wait_reason(&self, _symbol: &str) -> Option<String> {
        None
    }
}

fn side_of(x: f64) -> Side {
    if x >= 0.0 {
        Side::Buy
    } else {
        Side::Sell
    }
}

fn clamp01(x: f64) -> f64 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Distances shared by all strategies: target and stop from micro-volatility and spread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Exits {
    /// Target = max(tp_min_points, tp_vol_mult × 10 s micro-volatility × √ticks, tp_spread_mult × spread).
    pub tp_min_points: f64,
    pub tp_vol_mult: f64,
    pub tp_spread_mult: f64,
    /// Stop = sl_to_tp × target, at least sl_min_points.
    pub sl_to_tp: f64,
    pub sl_min_points: f64,
    /// Never trade when the spread exceeds this many points.
    pub max_spread_points: f64,
    /// HIGH RISK: no individual stop-loss from the strategy. The exit intelligence manages
    /// the position and the Risk Guardian still places its emergency stop at the broker
    /// (sized on `risk.max_loss_per_position_pct`): exposure limits, daily limits and the
    /// emergency stop stay active. Used by the V6 router / rule strategies when selected.
    pub no_individual_stop: bool,
}

impl Default for Exits {
    fn default() -> Self {
        Exits { tp_min_points: 8.0, tp_vol_mult: 0.6, tp_spread_mult: 3.0, sl_to_tp: 1.5, sl_min_points: 10.0, max_spread_points: 25.0, no_individual_stop: false }
    }
}

impl Exits {
    pub fn validate(&self) -> Result<(), String> {
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
        if !ok(self.tp_min_points, 1.0, 10_000.0) || !ok(self.tp_vol_mult, 0.0, 20.0) || !ok(self.tp_spread_mult, 1.0, 50.0) {
            return Err("cible invalide".into());
        }
        if !ok(self.sl_to_tp, 0.3, 10.0) || !ok(self.sl_min_points, 1.0, 10_000.0) || !ok(self.max_spread_points, 0.1, 10_000.0) {
            return Err("stop ou spread maximal invalide".into());
        }
        Ok(())
    }
    pub fn distances(&self, f: &TickFeatures) -> (f64, f64) {
        let w = f.w(10_000);
        let vol_move = w.micro_volatility * (w.ticks.max(1) as f64).sqrt();
        let tp = self.tp_min_points.max(self.tp_vol_mult * vol_move).max(self.tp_spread_mult * f.spread_points);
        let sl = (self.sl_to_tp * tp).max(self.sl_min_points);
        (tp, sl)
    }
    pub fn spread_ok(&self, f: &TickFeatures) -> bool {
        f.spread_points <= self.max_spread_points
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
    };
}

// ------------------------------------------------------------------ 1. momentum

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MomentumParams {
    pub window_ms: i64,
    pub min_velocity: f64,
    pub min_imbalance: f64,
    pub min_momentum: f64,
    pub min_ticks: usize,
    pub exits: Exits,
}
impl Default for MomentumParams {
    fn default() -> Self {
        MomentumParams { window_ms: 2_000, min_velocity: 3.0, min_imbalance: 0.4, min_momentum: 2.0, min_ticks: 8, exits: Exits::default() }
    }
}
impl MomentumParams {
    fn validate(&self) -> Result<(), String> {
        if self.min_velocity <= 0.0 || !(0.0..=1.0).contains(&self.min_imbalance) || self.min_momentum <= 0.0 || self.min_ticks < 2 {
            return Err("paramètres de momentum invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct TickMomentum {
    pub p: MomentumParams,
}
impl TickStrategy for TickMomentum {
    fn id(&self) -> &'static str {
        "tick_momentum"
    }
    fn name(&self) -> &'static str {
        "Tick Momentum"
    }
    fn description(&self) -> &'static str {
        "Suit un mouvement directionnel net sur quelques secondes : vitesse, déséquilibre des ticks et momentum normalisé au-dessus des seuils."
    }
    params_impl!(MomentumParams);
    fn evaluate(&self, f: &TickFeatures, _ctx: &MarketContext) -> Option<TickSignal> {
        let w = f.w(self.p.window_ms);
        if f.degraded || !self.p.exits.spread_ok(f) || w.ticks < self.p.min_ticks {
            return None;
        }
        let s = w.velocity.signum();
        if w.velocity.abs() < self.p.min_velocity || w.imbalance * s < self.p.min_imbalance || w.momentum * s < self.p.min_momentum {
            return None;
        }
        let (tp, sl) = self.p.exits.distances(f);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side: side_of(s),
            strength: clamp01((w.velocity.abs() / self.p.min_velocity - 1.0) / 2.0 + 0.3),
            tp_points: tp,
            sl_points: sl,
            reason: format!("momentum {:+.1} pts/s sur {} ms, déséquilibre {:+.2}", w.velocity, w.effective_ms, w.imbalance),
            evidence: vec![("velocity".into(), w.velocity), ("imbalance".into(), w.imbalance), ("momentum".into(), w.momentum)],
            invalidation: "le déséquilibre des ticks s'inverse ou la vitesse retombe sous le seuil".into(),
        })
    }
}

// ------------------------------------------------------------------ 2. acceleration

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AccelerationParams {
    pub min_acceleration: f64,
    pub min_burst: f64,
    pub min_ticks: usize,
    pub exits: Exits,
}
impl Default for AccelerationParams {
    fn default() -> Self {
        AccelerationParams { min_acceleration: 8.0, min_burst: 1.3, min_ticks: 6, exits: Exits::default() }
    }
}
impl AccelerationParams {
    fn validate(&self) -> Result<(), String> {
        if self.min_acceleration <= 0.0 || self.min_burst < 0.5 || self.min_ticks < 2 {
            return Err("paramètres d'accélération invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct TickAcceleration {
    pub p: AccelerationParams,
}
impl TickStrategy for TickAcceleration {
    fn id(&self) -> &'static str {
        "tick_acceleration"
    }
    fn name(&self) -> &'static str {
        "Tick Acceleration"
    }
    fn description(&self) -> &'static str {
        "Entre quand le mouvement de la dernière seconde accélère dans le sens des 3 dernières secondes, avec une hausse de l'activité."
    }
    params_impl!(AccelerationParams);
    fn evaluate(&self, f: &TickFeatures, _ctx: &MarketContext) -> Option<TickSignal> {
        let (w1, w3) = (f.w(1_000), f.w(3_000));
        if f.degraded || !self.p.exits.spread_ok(f) || w1.ticks < self.p.min_ticks {
            return None;
        }
        let s = w3.velocity.signum();
        if s == 0.0 || w1.acceleration * s < self.p.min_acceleration || w1.velocity * s <= 0.0 || f.burst < self.p.min_burst {
            return None;
        }
        let (tp, sl) = self.p.exits.distances(f);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side: side_of(s),
            strength: clamp01((w1.acceleration.abs() / self.p.min_acceleration - 1.0) / 3.0 + 0.3),
            tp_points: tp,
            sl_points: sl,
            reason: format!("accélération {:+.1} pts/s² (1 s) dans le sens de la vitesse 3 s {:+.1}, rafale ×{:.2}", w1.acceleration, w3.velocity, f.burst),
            evidence: vec![("acceleration_1s".into(), w1.acceleration), ("velocity_3s".into(), w3.velocity), ("burst".into(), f.burst)],
            invalidation: "l'accélération change de signe ou l'activité retombe".into(),
        })
    }
}

// ------------------------------------------------------------------ 3. micro reversal

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReversalParams {
    /// 5 s displacement must exceed this many 5 s micro-volatilities × √ticks (exhausted move).
    pub min_extension: f64,
    /// The last 500 ms must move against it with at least this imbalance.
    pub min_counter_imbalance: f64,
    pub exits: Exits,
}
impl Default for ReversalParams {
    fn default() -> Self {
        ReversalParams { min_extension: 2.5, min_counter_imbalance: 0.5, exits: Exits { tp_vol_mult: 0.4, ..Exits::default() } }
    }
}
impl ReversalParams {
    fn validate(&self) -> Result<(), String> {
        if self.min_extension <= 0.0 || !(0.0..=1.0).contains(&self.min_counter_imbalance) {
            return Err("paramètres de retournement invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct MicroReversal {
    pub p: ReversalParams,
}
impl TickStrategy for MicroReversal {
    fn id(&self) -> &'static str {
        "micro_reversal"
    }
    fn name(&self) -> &'static str {
        "Micro Reversal"
    }
    fn description(&self) -> &'static str {
        "Après un mouvement étendu sur 5 s, entre à contre-sens quand la dernière demi-seconde se retourne nettement."
    }
    params_impl!(ReversalParams);
    fn evaluate(&self, f: &TickFeatures, _ctx: &MarketContext) -> Option<TickSignal> {
        let (w5, w05) = (f.w(5_000), f.w(500));
        if f.degraded || !self.p.exits.spread_ok(f) || w5.ticks < 10 || w05.ticks < 3 {
            return None;
        }
        let ext = if w5.micro_volatility > 1e-9 { w5.displacement / (w5.micro_volatility * (w5.ticks as f64).sqrt()) } else { 0.0 };
        let s = ext.signum();
        if ext.abs() < self.p.min_extension || w05.imbalance * -s < self.p.min_counter_imbalance || w05.velocity * -s <= 0.0 {
            return None;
        }
        let (tp, sl) = self.p.exits.distances(f);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side: side_of(-s),
            strength: clamp01((ext.abs() / self.p.min_extension - 1.0) / 2.0 + 0.3),
            tp_points: tp,
            sl_points: sl,
            reason: format!("extension {ext:+.1} écarts-types sur 5 s puis retournement (500 ms: {:+.1} pts/s, déséquilibre {:+.2})", w05.velocity, w05.imbalance),
            evidence: vec![("extension_5s".into(), ext), ("velocity_500ms".into(), w05.velocity), ("imbalance_500ms".into(), w05.imbalance)],
            invalidation: "le prix dépasse de nouveau l'extrême du mouvement".into(),
        })
    }
}

// ------------------------------------------------------------------ 4. micro breakout

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BreakoutParams {
    /// 10 s range must be at most this many spreads (compression).
    pub max_range_spreads: f64,
    pub min_burst: f64,
    pub exits: Exits,
}
impl Default for BreakoutParams {
    fn default() -> Self {
        BreakoutParams { max_range_spreads: 8.0, min_burst: 1.2, exits: Exits::default() }
    }
}
impl BreakoutParams {
    fn validate(&self) -> Result<(), String> {
        if self.max_range_spreads <= 0.0 || self.min_burst < 0.5 {
            return Err("paramètres de cassure invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct MicroBreakout {
    pub p: BreakoutParams,
}
impl TickStrategy for MicroBreakout {
    fn id(&self) -> &'static str {
        "micro_breakout"
    }
    fn name(&self) -> &'static str {
        "Micro Breakout"
    }
    fn description(&self) -> &'static str {
        "Cassure d'une zone de compression de 10 s, confirmée sur 1 s, avec hausse d'activité et sans fausse cassure récente."
    }
    params_impl!(BreakoutParams);
    fn evaluate(&self, f: &TickFeatures, _ctx: &MarketContext) -> Option<TickSignal> {
        let (w1, w3, w10) = (f.w(1_000), f.w(3_000), f.w(10_000));
        if f.degraded || !self.p.exits.spread_ok(f) || w10.ticks < 15 || w1.breakout == 0 || w3.false_breakout != 0 {
            return None;
        }
        let compressed = w10.range <= self.p.max_range_spreads * f.spread_points.max(1.0);
        if !compressed || f.burst < self.p.min_burst || w3.breakout != w1.breakout {
            return None;
        }
        let s = w1.breakout as f64;
        let (tp, sl) = self.p.exits.distances(f);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side: side_of(s),
            strength: clamp01(0.3 + (f.burst - self.p.min_burst) / 3.0),
            tp_points: tp,
            sl_points: sl,
            reason: format!("cassure {} d'une compression de {:.1} pts (10 s), rafale ×{:.2}", if s > 0.0 { "haussière" } else { "baissière" }, w10.range, f.burst),
            evidence: vec![("range_10s".into(), w10.range), ("burst".into(), f.burst), ("breakout_1s".into(), s)],
            invalidation: "retour du prix dans la zone de compression (fausse cassure)".into(),
        })
    }
}

// ------------------------------------------------------------------ 5. oscillation capture

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OscillationParams {
    pub min_oscillation: f64,
    /// 10 s range must be at least this many spreads (room for a profit).
    pub min_range_spreads: f64,
    /// Enter in the outer `edge` share of the range (0.2 = top/bottom 20 %).
    pub edge: f64,
    pub exits: Exits,
}
impl Default for OscillationParams {
    fn default() -> Self {
        OscillationParams { min_oscillation: 0.55, min_range_spreads: 4.0, edge: 0.15, exits: Exits { tp_vol_mult: 0.3, ..Exits::default() } }
    }
}
impl OscillationParams {
    fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.min_oscillation) || self.min_range_spreads <= 0.0 || !(0.01..=0.5).contains(&self.edge) {
            return Err("paramètres d'oscillation invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct OscillationCapture {
    pub p: OscillationParams,
}
impl TickStrategy for OscillationCapture {
    fn id(&self) -> &'static str {
        "oscillation_capture"
    }
    fn name(&self) -> &'static str {
        "Oscillation Capture"
    }
    fn description(&self) -> &'static str {
        "Dans un marché qui oscille sans direction sur 10 s, achète le bas et vend le haut de la zone, cible au plus la moitié de la zone."
    }
    params_impl!(OscillationParams);
    fn evaluate(&self, f: &TickFeatures, _ctx: &MarketContext) -> Option<TickSignal> {
        let w10 = f.w(10_000);
        let w05 = f.w(500);
        if f.degraded || !self.p.exits.spread_ok(f) || w10.ticks < 20 {
            return None;
        }
        if w10.oscillation < self.p.min_oscillation || w10.range < self.p.min_range_spreads * f.spread_points.max(1.0) || w10.momentum.abs() > 1.5 {
            return None;
        }
        let side = if w10.range_position <= self.p.edge && w05.velocity >= 0.0 {
            Side::Buy
        } else if w10.range_position >= 1.0 - self.p.edge && w05.velocity <= 0.0 {
            Side::Sell
        } else {
            return None;
        };
        let (tp0, sl0) = self.p.exits.distances(f);
        let tp = tp0.min(w10.range * 0.5).max(self.p.exits.tp_min_points);
        let sl = sl0.max(w10.range * 0.5);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side,
            strength: clamp01(w10.oscillation),
            tp_points: tp,
            sl_points: sl,
            reason: format!("oscillation {:.2} sur 10 s, zone de {:.1} pts, prix à {:.0} % de la zone", w10.oscillation, w10.range, w10.range_position * 100.0),
            evidence: vec![("oscillation_10s".into(), w10.oscillation), ("range_10s".into(), w10.range), ("range_position".into(), w10.range_position)],
            invalidation: "sortie de la zone (le marché prend une direction)".into(),
        })
    }
}

// ------------------------------------------------------------------ 6. spread-aware

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpreadAwareParams {
    /// Projected move (velocity × horizon) must be at least this many total costs.
    pub min_cost_multiple: f64,
    pub horizon_s: f64,
    /// Refuse when the spread is this many deviations above its recent mean.
    pub max_spread_z: f64,
    pub exits: Exits,
}
impl Default for SpreadAwareParams {
    fn default() -> Self {
        SpreadAwareParams { min_cost_multiple: 3.0, horizon_s: 3.0, max_spread_z: 1.0, exits: Exits::default() }
    }
}
impl SpreadAwareParams {
    fn validate(&self) -> Result<(), String> {
        if self.min_cost_multiple < 1.0 || !(0.2..=60.0).contains(&self.horizon_s) || self.max_spread_z <= 0.0 {
            return Err("paramètres spread-aware invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct SpreadAwareScalping {
    pub p: SpreadAwareParams,
}
impl TickStrategy for SpreadAwareScalping {
    fn id(&self) -> &'static str {
        "spread_aware"
    }
    fn name(&self) -> &'static str {
        "Spread-Aware Scalping"
    }
    fn description(&self) -> &'static str {
        "N'entre que si le mouvement projeté couvre plusieurs fois le coût total (spread + commission) et si le spread est normal."
    }
    params_impl!(SpreadAwareParams);
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        let w2 = f.w(2_000);
        if f.degraded || !self.p.exits.spread_ok(f) || w2.ticks < 6 || f.spread_z > self.p.max_spread_z {
            return None;
        }
        let cost = f.spread_points + ctx.commission_points;
        let projected = w2.velocity * self.p.horizon_s;
        if projected.abs() < self.p.min_cost_multiple * cost.max(0.1) || w2.imbalance * projected.signum() < 0.2 {
            return None;
        }
        let (tp, sl) = self.p.exits.distances(f);
        let tp = tp.max(self.p.min_cost_multiple * cost);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side: side_of(projected),
            strength: clamp01(projected.abs() / (self.p.min_cost_multiple * cost.max(0.1)) / 3.0),
            tp_points: tp,
            sl_points: (self.p.exits.sl_to_tp * tp).max(sl),
            reason: format!("mouvement projeté {projected:+.1} pts sur {:.0} s pour un coût de {cost:.1} pts", self.p.horizon_s),
            evidence: vec![("projected".into(), projected), ("cost_points".into(), cost), ("spread_z".into(), f.spread_z)],
            invalidation: "élargissement du spread ou vitesse insuffisante pour couvrir les coûts".into(),
        })
    }
}

// ------------------------------------------------------------------ 7. volatility adaptive

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VolAdaptiveParams {
    /// 3 s displacement must exceed k × 10 s micro-volatility × √(3 s ticks).
    pub k: f64,
    /// Ignore markets whose 10 s micro-volatility is below this (points).
    pub min_volatility: f64,
    pub exits: Exits,
}
impl Default for VolAdaptiveParams {
    fn default() -> Self {
        VolAdaptiveParams { k: 1.8, min_volatility: 0.3, exits: Exits { tp_vol_mult: 0.8, ..Exits::default() } }
    }
}
impl VolAdaptiveParams {
    fn validate(&self) -> Result<(), String> {
        if self.k <= 0.0 || self.min_volatility < 0.0 {
            return Err("paramètres de volatilité invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct VolatilityAdaptive {
    pub p: VolAdaptiveParams,
}
impl TickStrategy for VolatilityAdaptive {
    fn id(&self) -> &'static str {
        "volatility_adaptive"
    }
    fn name(&self) -> &'static str {
        "Volatility Adaptive Scalping"
    }
    fn description(&self) -> &'static str {
        "Seuils proportionnels à la micro-volatilité : un mouvement de 3 s n'est retenu que s'il est grand par rapport au bruit du moment."
    }
    params_impl!(VolAdaptiveParams);
    fn evaluate(&self, f: &TickFeatures, _ctx: &MarketContext) -> Option<TickSignal> {
        let (w3, w10) = (f.w(3_000), f.w(10_000));
        if f.degraded || !self.p.exits.spread_ok(f) || w3.ticks < 6 || w10.micro_volatility < self.p.min_volatility {
            return None;
        }
        let noise = w10.micro_volatility * (w3.ticks as f64).sqrt();
        if w3.displacement.abs() < self.p.k * noise || w3.persistence < 0.25 {
            return None;
        }
        let (tp, sl) = self.p.exits.distances(f);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side: side_of(w3.displacement),
            strength: clamp01((w3.displacement.abs() / (self.p.k * noise) - 1.0) / 2.0 + 0.3),
            tp_points: tp,
            sl_points: sl,
            reason: format!("déplacement 3 s {:+.1} pts pour un bruit de {noise:.1} pts (k = {:.1})", w3.displacement, self.p.k),
            evidence: vec![("displacement_3s".into(), w3.displacement), ("noise".into(), noise), ("micro_vol_10s".into(), w10.micro_volatility)],
            invalidation: "le mouvement retombe dans le bruit".into(),
        })
    }
}

// ------------------------------------------------------------------ 8. directional imbalance

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImbalanceParams {
    pub min_imbalance_3s: f64,
    pub min_imbalance_1s: f64,
    pub min_ticks: usize,
    pub exits: Exits,
}
impl Default for ImbalanceParams {
    fn default() -> Self {
        ImbalanceParams { min_imbalance_3s: 0.6, min_imbalance_1s: 0.5, min_ticks: 10, exits: Exits::default() }
    }
}
impl ImbalanceParams {
    fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.min_imbalance_3s) || !(0.0..=1.0).contains(&self.min_imbalance_1s) || self.min_ticks < 2 {
            return Err("paramètres de déséquilibre invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct DirectionalImbalance {
    pub p: ImbalanceParams,
}
impl TickStrategy for DirectionalImbalance {
    fn id(&self) -> &'static str {
        "directional_imbalance"
    }
    fn name(&self) -> &'static str {
        "Directional Imbalance"
    }
    fn description(&self) -> &'static str {
        "Pression directionnelle : une large majorité de ticks dans un sens, sur 3 s et sur 1 s, avec un déplacement dans le même sens."
    }
    params_impl!(ImbalanceParams);
    fn evaluate(&self, f: &TickFeatures, _ctx: &MarketContext) -> Option<TickSignal> {
        let (w1, w3) = (f.w(1_000), f.w(3_000));
        if f.degraded || !self.p.exits.spread_ok(f) || w3.ticks < self.p.min_ticks {
            return None;
        }
        let s = w3.imbalance.signum();
        if w3.imbalance.abs() < self.p.min_imbalance_3s || w1.imbalance * s < self.p.min_imbalance_1s || w3.displacement * s <= 0.0 {
            return None;
        }
        let (tp, sl) = self.p.exits.distances(f);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side: side_of(s),
            strength: clamp01(w3.imbalance.abs()),
            tp_points: tp,
            sl_points: sl,
            reason: format!("déséquilibre {:+.2} (3 s) et {:+.2} (1 s), déplacement {:+.1} pts", w3.imbalance, w1.imbalance, w3.displacement),
            evidence: vec![("imbalance_3s".into(), w3.imbalance), ("imbalance_1s".into(), w1.imbalance), ("displacement_3s".into(), w3.displacement)],
            invalidation: "le déséquilibre d'1 s change de signe".into(),
        })
    }
}

// ------------------------------------------------------------------ 9. multi-timeframe scalping

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MtfParams {
    pub min_context_strength: f64,
    pub min_velocity: f64,
    pub exits: Exits,
}
impl Default for MtfParams {
    fn default() -> Self {
        MtfParams { min_context_strength: 0.5, min_velocity: 2.0, exits: Exits::default() }
    }
}
impl MtfParams {
    fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.min_context_strength) || self.min_velocity <= 0.0 {
            return Err("paramètres multi-unités invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct MtfScalping {
    pub p: MtfParams,
}
impl TickStrategy for MtfScalping {
    fn id(&self) -> &'static str {
        "mtf_scalping"
    }
    fn name(&self) -> &'static str {
        "Multi-Timeframe Scalping"
    }
    fn description(&self) -> &'static str {
        "Momentum des ticks seulement dans le sens du contexte des bougies (M1 à H1) quand ce contexte est net."
    }
    params_impl!(MtfParams);
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        let w2 = f.w(2_000);
        let (bias, strength) = ctx.mtf_bias?;
        if f.degraded || !self.p.exits.spread_ok(f) || w2.ticks < 6 || strength < self.p.min_context_strength {
            return None;
        }
        if w2.velocity * bias.sign() < self.p.min_velocity || w2.imbalance * bias.sign() < 0.3 {
            return None;
        }
        let (tp, sl) = self.p.exits.distances(f);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side: bias,
            strength: clamp01(strength * 0.6 + (w2.velocity.abs() / self.p.min_velocity - 1.0) / 4.0),
            tp_points: tp,
            sl_points: sl,
            reason: format!("contexte {} ({:.0} %) et ticks dans le même sens ({:+.1} pts/s)", ctx.mtf_summary, strength * 100.0, w2.velocity),
            evidence: vec![("context_strength".into(), strength), ("velocity_2s".into(), w2.velocity)],
            invalidation: "le contexte des bougies change ou les ticks se retournent".into(),
        })
    }
}

// ------------------------------------------------------------------ 10. news-aware

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NewsAwareParams {
    /// Trade the continuation only between these minutes after a high-impact release.
    pub settle_min: f64,
    pub max_min: f64,
    pub min_velocity: f64,
    pub max_spread_z: f64,
    pub exits: Exits,
}
impl Default for NewsAwareParams {
    fn default() -> Self {
        NewsAwareParams { settle_min: 3.0, max_min: 30.0, min_velocity: 4.0, max_spread_z: 0.5, exits: Exits { tp_vol_mult: 1.0, ..Exits::default() } }
    }
}
impl NewsAwareParams {
    fn validate(&self) -> Result<(), String> {
        if self.settle_min < 0.0 || self.max_min <= self.settle_min || self.min_velocity <= 0.0 {
            return Err("paramètres news-aware invalides".into());
        }
        self.exits.validate()
    }
}
#[derive(Default)]
pub struct NewsAwareScalping {
    pub p: NewsAwareParams,
}
impl TickStrategy for NewsAwareScalping {
    fn id(&self) -> &'static str {
        "news_aware"
    }
    fn name(&self) -> &'static str {
        "News-Aware Scalping"
    }
    fn description(&self) -> &'static str {
        "Après une publication importante, attend la normalisation du spread puis suit la direction installée ; inactive en dehors de ces fenêtres."
    }
    params_impl!(NewsAwareParams);
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        let since = ctx.minutes_since_major_news?;
        if since < self.p.settle_min || since > self.p.max_min || f.degraded || !self.p.exits.spread_ok(f) || f.spread_z > self.p.max_spread_z || ctx.news_blocked {
            return None;
        }
        let w3 = f.w(3_000);
        if w3.velocity.abs() < self.p.min_velocity || w3.persistence < 0.3 || w3.imbalance * w3.velocity.signum() < 0.3 {
            return None;
        }
        let (tp, sl) = self.p.exits.distances(f);
        Some(TickSignal {
            strategy_id: self.id().into(),
            side: side_of(w3.velocity),
            strength: clamp01((w3.velocity.abs() / self.p.min_velocity - 1.0) / 2.0 + 0.3),
            tp_points: tp,
            sl_points: sl,
            reason: format!("{since:.0} min après une publication importante, spread normalisé, vitesse {:+.1} pts/s", w3.velocity),
            evidence: vec![("minutes_since_news".into(), since), ("velocity_3s".into(), w3.velocity), ("spread_z".into(), f.spread_z)],
            invalidation: "nouvel élargissement du spread ou retournement du mouvement post-publication".into(),
        })
    }
}

/// The ten tick strategies with their default parameters.
pub fn default_tick_strategies() -> Vec<Box<dyn TickStrategy>> {
    vec![
        Box::<TickMomentum>::default(),
        Box::<TickAcceleration>::default(),
        Box::<MicroReversal>::default(),
        Box::<MicroBreakout>::default(),
        Box::<OscillationCapture>::default(),
        Box::<SpreadAwareScalping>::default(),
        Box::<VolatilityAdaptive>::default(),
        Box::<DirectionalImbalance>::default(),
        Box::<MtfScalping>::default(),
        Box::<NewsAwareScalping>::default(),
    ]
}

/// Build one strategy by id with stored parameters (empty object = defaults): the ten
/// research tick strategies, the named V1–V6, or a user rule strategy (`custom_…`, whose
/// parameters are its [`crate::rules::RuleSpec`]).
pub fn build_tick_strategy(id: &str, params: &serde_json::Value) -> Result<Box<dyn TickStrategy>, String> {
    if crate::rules::is_custom_id(id) {
        let spec: crate::rules::RuleSpec = serde_json::from_value(params.clone()).map_err(|e| format!("règles de {id} illisibles: {e}"))?;
        return Ok(Box::new(crate::rules::RuleStrategy::new(id, spec)?));
    }
    let mut s = default_tick_strategies()
        .into_iter()
        .chain(crate::named::named_strategies())
        .find(|s| s.id() == id)
        .ok_or_else(|| format!("stratégie tick inconnue: {id}"))?;
    if !params.is_null() && params != &serde_json::json!({}) {
        s.set_params(params)?;
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{FeatureConfig, TickWindows};
    use crate::RichTick;

    fn features_from(mids: &[f64], step: i64) -> TickFeatures {
        let mut ws = TickWindows::new(FeatureConfig::default(), 0.00001);
        let mut ts = 1_000_000;
        for m in mids {
            ts += step;
            let bid = m * 0.00001 - 0.00001;
            ws.push(&RichTick::basic(ts, bid, bid + 0.00002));
        }
        ws.features().unwrap()
    }

    #[test]
    fn ten_distinct_strategies_with_round_trip_params() {
        let all = default_tick_strategies();
        assert_eq!(all.len(), 10);
        let mut ids: Vec<_> = all.iter().map(|s| s.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 10);
        for s in &all {
            let p = s.params();
            let rebuilt = build_tick_strategy(s.id(), &p).unwrap();
            assert_eq!(rebuilt.params(), p);
        }
        assert!(build_tick_strategy("tick_momentum", &serde_json::json!({ "min_velocity": -1.0 })).is_err());
        assert!(build_tick_strategy("nope", &serde_json::json!({})).is_err());
    }

    #[test]
    fn momentum_fires_on_a_clean_up_move_and_not_on_noise() {
        let ctx = MarketContext::default();
        let up: Vec<f64> = (0..120).map(|i| 110_000.0 + (i as f64) * 0.8 + if i % 5 == 0 { -0.5 } else { 0.0 }).collect();
        let f = features_from(&up, 100);
        let s = TickMomentum::default().evaluate(&f, &ctx).expect("signal");
        assert_eq!(s.side, Side::Buy);
        assert!(s.tp_points >= 8.0 && s.sl_points >= s.tp_points);
        assert!(!s.reason.is_empty() && !s.invalidation.is_empty());

        let noise: Vec<f64> = (0..120).map(|i| 110_000.0 + if i % 2 == 0 { 0.0 } else { 2.0 }).collect();
        let f = features_from(&noise, 100);
        for s in default_tick_strategies() {
            if s.id() == "oscillation_capture" {
                continue;
            }
            assert!(s.evaluate(&f, &ctx).is_none(), "{} fired on pure noise", s.id());
        }
    }

    #[test]
    fn wide_spread_and_degraded_ticks_silence_every_strategy() {
        let ctx = MarketContext { mtf_bias: Some((Side::Buy, 1.0)), minutes_since_major_news: Some(5.0), ..Default::default() };
        let up: Vec<f64> = (0..120).map(|i| 110_000.0 + i as f64).collect();
        let mut f = features_from(&up, 100);
        f.degraded = true;
        assert!(default_tick_strategies().iter().all(|s| s.evaluate(&f, &ctx).is_none()));
        f.degraded = false;
        f.spread_points = 500.0;
        assert!(default_tick_strategies().iter().all(|s| s.evaluate(&f, &ctx).is_none()));
    }

    #[test]
    fn mtf_scalping_requires_context_and_follows_it() {
        let up: Vec<f64> = (0..120).map(|i| 110_000.0 + i as f64).collect();
        let f = features_from(&up, 100);
        let s = MtfScalping::default();
        assert!(s.evaluate(&f, &MarketContext::default()).is_none());
        let against = MarketContext { mtf_bias: Some((Side::Sell, 0.9)), ..Default::default() };
        assert!(s.evaluate(&f, &against).is_none());
        let with = MarketContext { mtf_bias: Some((Side::Buy, 0.9)), mtf_summary: "M5/M15 haussiers".into(), ..Default::default() };
        assert_eq!(s.evaluate(&f, &with).unwrap().side, Side::Buy);
    }

    #[test]
    fn oscillation_capture_buys_the_bottom_of_a_range() {
        // 0..6 point sawtooth for 12 s, ending at the low.
        let mut v: Vec<f64> = (0..120).map(|i| 110_000.0 + [0.0, 6.0][i % 2]).collect();
        v.extend([110_000.0, 110_001.0]); // bottom, first uptick
        let f = features_from(&v, 100);
        let ctx = MarketContext::default();
        let p = OscillationParams { min_range_spreads: 2.0, edge: 0.2, exits: Exits { tp_min_points: 2.0, ..Default::default() }, ..Default::default() };
        let s = OscillationCapture { p }.evaluate(&f, &ctx).expect("signal");
        assert_eq!(s.side, Side::Buy);
        assert!(s.tp_points <= 3.0 + 1e-9);
    }
}
