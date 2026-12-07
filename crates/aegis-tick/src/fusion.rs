//! Fusion: from the strategies' proposals and the market context to one decision.
//!
//! The fusion engine weighs the proposals (weights learned from experience), looks
//! for contradictions (both sides proposed, candle context against the ticks, news,
//! abnormal spread, degraded data) and checks that the target covers the costs.
//! WAIT is a real decision and always comes with its reasons.

use crate::features::TickFeatures;
use crate::strategies::{TickSignal, TickStrategy};
use aegis_types::{Side, TimestampMs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What the engine knows besides the ticks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MarketContext {
    /// Direction and strength (0..1) of the candle context (M1..H1), when clear.
    pub mtf_bias: Option<(Side, f64)>,
    pub mtf_summary: String,
    /// Higher-timeframe regime label (for the explanation only).
    pub regime: String,
    /// Commission per round trip expressed in points for the traded volume.
    pub commission_points: f64,
    /// Expected slippage in points (measured on recent fills).
    pub slippage_points: f64,
    /// News Intelligence forbids new entries right now.
    pub news_blocked: bool,
    /// News Intelligence asks for caution (contradiction weight).
    pub news_caution: bool,
    pub news_reason: String,
    /// Minutes since the last high-impact release on the instrument's currencies.
    pub minutes_since_major_news: Option<f64>,
    /// CLOSED candles of the context timeframe (oldest first, at most a few hundred) for the
    /// strategies that read indicators (V1, V3–V6, rules). Shared, never serialized.
    #[serde(skip)]
    pub bars: std::sync::Arc<Vec<crate::indic::CtxBar>>,
    /// Timeframe of `bars` ("M1" by default).
    #[serde(default)]
    pub bars_tf: String,
    /// The M1 candle in progress (Bid, built from every tick), refreshed at each evaluation.
    /// `None` when unknown (no tick yet in this minute, or replay without it).
    #[serde(default)]
    pub forming_m1: Option<crate::indic::CtxBar>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FusionConfig {
    /// Winning side score must reach this (sum of strength × weight).
    pub min_score: f64,
    /// Opposite side score above this share of the winning score = contradiction → WAIT.
    pub max_opposition: f64,
    /// Candle context against the ticks with at least this strength → WAIT.
    pub mtf_veto_strength: f64,
    /// Target must cover total costs (spread + commission + slippage) this many times.
    pub min_target_cost_ratio: f64,
    /// Spread z-score above this → WAIT.
    pub max_spread_z: f64,
    /// At most one decision (other than WAIT) per symbol per this many ms.
    pub min_interval_ms: i64,
}

impl Default for FusionConfig {
    fn default() -> Self {
        FusionConfig { min_score: 0.35, max_opposition: 0.5, mtf_veto_strength: 0.6, min_target_cost_ratio: 2.0, max_spread_z: 2.5, min_interval_ms: 1_000 }
    }
}

impl FusionConfig {
    pub fn validate(&self) -> Result<(), String> {
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
        if !ok(self.min_score, 0.0, 10.0) || !ok(self.max_opposition, 0.0, 1.0) || !ok(self.mtf_veto_strength, 0.0, 1.0) {
            return Err("tick.fusion: seuils invalides".into());
        }
        if !ok(self.min_target_cost_ratio, 1.0, 20.0) || !ok(self.max_spread_z, 0.0, 20.0) || !(0..=600_000).contains(&self.min_interval_ms) {
            return Err("tick.fusion: coûts, spread ou intervalle invalides".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DecisionAction {
    Buy,
    Sell,
    Wait,
}

impl DecisionAction {
    pub fn side(self) -> Option<Side> {
        match self {
            DecisionAction::Buy => Some(Side::Buy),
            DecisionAction::Sell => Some(Side::Sell),
            DecisionAction::Wait => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            DecisionAction::Buy => "BUY",
            DecisionAction::Sell => "SELL",
            DecisionAction::Wait => "WAIT",
        }
    }
}

/// One fused decision, fully explained.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub ts_ms: TimestampMs,
    pub symbol: String,
    pub action: DecisionAction,
    /// Reference price (ask for BUY, bid for SELL, mid for WAIT).
    pub price: f64,
    /// Strategy whose proposal carries the levels.
    pub strategy_id: Option<String>,
    pub tp_points: f64,
    pub sl_points: f64,
    pub buy_score: f64,
    pub sell_score: f64,
    /// Confidence = winning score / (winning + opposing + 1), in [0, 1). Not a probability.
    pub confidence: f64,
    /// Total cost of a round trip, points (spread + commission + slippage).
    pub cost_points: f64,
    /// Gross target minus costs, points.
    pub net_target_points: f64,
    pub reasons: Vec<String>,
    pub contradictions: Vec<String>,
    pub invalidation: String,
    pub signals: Vec<TickSignal>,
    /// Features the decision was taken on (500 ms / 2 s / 10 s summary).
    pub features: BTreeMap<String, f64>,
}

/// Run every enabled strategy and fuse their proposals.
pub fn decide(
    symbol: &str,
    f: &TickFeatures,
    ctx: &MarketContext,
    strategies: &[(&dyn TickStrategy, f64)],
    cfg: &FusionConfig,
) -> Decision {
    let signals: Vec<TickSignal> = strategies.iter().filter_map(|(s, _)| s.evaluate(f, ctx)).collect();
    let weight = |id: &str| strategies.iter().find(|(s, _)| s.id() == id).map(|(_, w)| *w).unwrap_or(1.0);
    fuse(symbol, f, ctx, signals, &weight, cfg)
}

pub fn fuse(symbol: &str, f: &TickFeatures, ctx: &MarketContext, signals: Vec<TickSignal>, weight: &dyn Fn(&str) -> f64, cfg: &FusionConfig) -> Decision {
    let mut buy = 0.0;
    let mut sell = 0.0;
    for s in &signals {
        let w = weight(&s.strategy_id).max(0.0);
        match s.side {
            Side::Buy => buy += s.strength * w,
            Side::Sell => sell += s.strength * w,
        }
    }
    let cost = f.spread_points + ctx.commission_points + ctx.slippage_points.max(0.0);
    let mut features = BTreeMap::new();
    for (ms, tag) in [(500, "500ms"), (2_000, "2s"), (10_000, "10s")] {
        let w = f.w(ms);
        features.insert(format!("velocity_{tag}"), w.velocity);
        features.insert(format!("imbalance_{tag}"), w.imbalance);
        features.insert(format!("micro_vol_{tag}"), w.micro_volatility);
        features.insert(format!("ticks_{tag}"), w.ticks as f64);
    }
    features.insert("spread_points".into(), f.spread_points);
    features.insert("spread_z".into(), f.spread_z);
    features.insert("burst".into(), f.burst);

    let mut d = Decision {
        ts_ms: f.ts_ms,
        symbol: symbol.to_string(),
        action: DecisionAction::Wait,
        price: (f.bid + f.ask) / 2.0,
        strategy_id: None,
        tp_points: 0.0,
        sl_points: 0.0,
        buy_score: buy,
        sell_score: sell,
        confidence: 0.0,
        cost_points: cost,
        net_target_points: 0.0,
        reasons: Vec::new(),
        contradictions: Vec::new(),
        invalidation: String::new(),
        signals: Vec::new(),
        features,
    };
    if signals.is_empty() {
        d.reasons.push(format!("aucune stratégie ne voit d'opportunité (activité {}, spread {:.1} pts)", f.activity, f.spread_points));
        return d;
    }
    let (side, win, opp) = if buy >= sell { (Side::Buy, buy, sell) } else { (Side::Sell, sell, buy) };
    d.confidence = win / (win + opp + 1.0);
    let best = signals
        .iter()
        .filter(|s| s.side == side)
        .max_by(|a, b| (a.strength * weight(&a.strategy_id)).total_cmp(&(b.strength * weight(&b.strategy_id))))
        .cloned();
    for s in &signals {
        d.reasons.push(format!("{} propose {}: {}", s.strategy_id, s.side.as_str().to_uppercase(), s.reason));
    }
    // Contradictions.
    if opp > 0.0 && opp >= cfg.max_opposition * win {
        d.contradictions.push(format!("propositions opposées: achat {buy:.2} / vente {sell:.2}"));
    }
    if let Some((bias, strength)) = ctx.mtf_bias {
        if bias != side && strength >= cfg.mtf_veto_strength {
            d.contradictions.push(format!("contexte des bougies opposé ({}, {:.0} %)", ctx.mtf_summary, strength * 100.0));
        }
    }
    if ctx.news_blocked {
        d.contradictions.push(format!("actualités: entrées suspendues ({})", ctx.news_reason));
    }
    if f.degraded {
        d.contradictions.push("dernier tick suspect ou après une interruption".into());
    }
    if f.spread_z > cfg.max_spread_z {
        d.contradictions.push(format!("spread anormal ({:.1} écarts-types)", f.spread_z));
    }
    if win < cfg.min_score {
        d.contradictions.push(format!("score {win:.2} sous le minimum {:.2}", cfg.min_score));
    }
    let Some(best) = best else {
        return d;
    };
    d.tp_points = best.tp_points;
    d.sl_points = best.sl_points;
    d.net_target_points = best.tp_points - cost;
    if best.tp_points < cfg.min_target_cost_ratio * cost {
        d.contradictions.push(format!("cible {:.1} pts < {:.1} × coûts ({cost:.1} pts)", best.tp_points, cfg.min_target_cost_ratio));
    }
    d.strategy_id = Some(best.strategy_id.clone());
    d.invalidation = best.invalidation.clone();
    d.signals = signals;
    if ctx.news_caution && !ctx.news_blocked {
        d.reasons.push(format!("prudence actualités: {}", ctx.news_reason));
    }
    if d.contradictions.is_empty() {
        d.action = if side == Side::Buy { DecisionAction::Buy } else { DecisionAction::Sell };
        d.price = if side == Side::Buy { f.ask } else { f.bid };
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{FeatureConfig, TickWindows};
    use crate::strategies::default_tick_strategies;
    use crate::RichTick;

    fn feats(mids: &[f64]) -> TickFeatures {
        let mut ws = TickWindows::new(FeatureConfig::default(), 0.00001);
        let mut ts = 1_000_000;
        for m in mids {
            ts += 100;
            let bid = m * 0.00001 - 0.00001;
            ws.push(&RichTick::basic(ts, bid, bid + 0.00002));
        }
        ws.features().unwrap()
    }

    fn sig(id: &str, side: Side, strength: f64, tp: f64) -> TickSignal {
        TickSignal { strategy_id: id.into(), side, strength, tp_points: tp, sl_points: tp * 1.5, reason: "r".into(), evidence: vec![], invalidation: "i".into() }
    }

    #[test]
    fn no_signal_is_an_explained_wait() {
        let f = feats(&[110_000.0; 50]);
        let all = default_tick_strategies();
        let refs: Vec<(&dyn TickStrategy, f64)> = all.iter().map(|s| (s.as_ref(), 1.0)).collect();
        let d = decide("EURUSD", &f, &MarketContext::default(), &refs, &FusionConfig::default());
        assert_eq!(d.action, DecisionAction::Wait);
        assert!(d.reasons[0].contains("aucune stratégie"));
    }

    #[test]
    fn clean_move_gives_buy_with_levels_and_costs() {
        let up: Vec<f64> = (0..120).map(|i| 110_000.0 + i as f64).collect();
        let f = feats(&up);
        let all = default_tick_strategies();
        let refs: Vec<(&dyn TickStrategy, f64)> = all.iter().map(|s| (s.as_ref(), 1.0)).collect();
        let d = decide("EURUSD", &f, &MarketContext { commission_points: 1.0, ..Default::default() }, &refs, &FusionConfig::default());
        assert_eq!(d.action, DecisionAction::Buy, "{:?}", d.contradictions);
        assert!(d.price == f.ask && d.tp_points > d.cost_points && d.sl_points > 0.0);
        assert!((d.cost_points - 3.0).abs() < 1e-9);
        assert!(d.confidence > 0.0 && d.confidence < 1.0);
    }

    #[test]
    fn contradictions_force_wait() {
        let up: Vec<f64> = (0..120).map(|i| 110_000.0 + i as f64).collect();
        let f = feats(&up);
        let one = |_: &str| 1.0;
        let cfg = FusionConfig::default();
        // both sides
        let d = fuse("X", &f, &MarketContext::default(), vec![sig("a", Side::Buy, 0.8, 20.0), sig("b", Side::Sell, 0.7, 20.0)], &one, &cfg);
        assert_eq!(d.action, DecisionAction::Wait);
        assert!(d.contradictions.iter().any(|c| c.contains("opposées")));
        // candle context against
        let ctx = MarketContext { mtf_bias: Some((Side::Sell, 0.8)), mtf_summary: "H1 baissier".into(), ..Default::default() };
        let d = fuse("X", &f, &ctx, vec![sig("a", Side::Buy, 0.8, 20.0)], &one, &cfg);
        assert!(d.contradictions.iter().any(|c| c.contains("bougies")));
        // news
        let ctx = MarketContext { news_blocked: true, news_reason: "NFP".into(), ..Default::default() };
        assert_eq!(fuse("X", &f, &ctx, vec![sig("a", Side::Buy, 0.8, 20.0)], &one, &cfg).action, DecisionAction::Wait);
        // target too small for costs
        let ctx = MarketContext { commission_points: 5.0, ..Default::default() };
        let d = fuse("X", &f, &ctx, vec![sig("a", Side::Buy, 0.8, 10.0)], &one, &cfg);
        assert!(d.contradictions.iter().any(|c| c.contains("coûts")));
        // learned weight 0 removes a strategy's vote
        let zero = |id: &str| if id == "a" { 0.0 } else { 1.0 };
        let d = fuse("X", &f, &MarketContext::default(), vec![sig("a", Side::Buy, 0.9, 20.0)], &zero, &cfg);
        assert_eq!(d.action, DecisionAction::Wait);
    }
}
