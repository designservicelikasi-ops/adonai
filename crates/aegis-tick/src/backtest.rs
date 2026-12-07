//! Tick backtester: replays stored ticks in order through the live code
//! (features → strategies → fusion → exit intelligence) with bid/ask, variable
//! spread, commission, slippage and latency. Results are research only.

use crate::exit::{self, ExitAction, ExitConfig, PositionState};
use crate::features::{FeatureConfig, TickFeatures, TickWindows};
use crate::fusion::{self, DecisionAction, FusionConfig, MarketContext};
use crate::strategies::TickStrategy;
use crate::RichTick;
use aegis_types::{Side, TimestampMs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TickBacktestConfig {
    pub point: f64,
    /// Value of one point for 1 lot, account currency.
    pub point_value: f64,
    pub volume: f64,
    /// Commission per lot per round trip, account currency (positive = cost).
    pub commission_per_lot: f64,
    /// Adverse slippage applied to every fill, points.
    pub slippage_points: f64,
    /// Delay between the decision and the fill (the fill uses the first tick after it).
    pub latency_ms: i64,
    /// Use the exit intelligence (otherwise only TP/SL/time).
    pub exit_intelligence: bool,
    /// Stop new entries after this many consecutive losses (0 = never).
    pub max_consecutive_losses: u32,
    /// Max loss for the whole run, account currency (0 = none).
    pub max_total_loss: f64,
}

impl Default for TickBacktestConfig {
    fn default() -> Self {
        TickBacktestConfig { point: 0.00001, point_value: 1.0, volume: 0.01, commission_per_lot: 7.0, slippage_points: 0.5, latency_ms: 150, exit_intelligence: true, max_consecutive_losses: 0, max_total_loss: 0.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickTrade {
    pub strategy_id: String,
    pub side: Side,
    pub decision_ts: TimestampMs,
    pub entry_ts: TimestampMs,
    pub exit_ts: TimestampMs,
    pub entry: f64,
    pub exit: f64,
    pub gross: f64,
    pub commission: f64,
    pub slippage_cost: f64,
    pub spread_cost: f64,
    pub net: f64,
    pub mfe_points: f64,
    pub mae_points: f64,
    pub exit_reason: String,
    pub hour_utc: u32,
    /// Feature vector at the decision (for learning).
    pub features: Vec<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TickMetrics {
    pub trades: u32,
    pub wins: u32,
    pub gross_profit: f64,
    pub net_profit: f64,
    pub win_rate: f64,
    pub profit_factor: Option<f64>,
    pub expectancy: f64,
    pub avg_win: f64,
    pub avg_loss: f64,
    pub max_drawdown: f64,
    pub avg_hold_ms: f64,
    pub costs: f64,
    pub slippage: f64,
    pub decisions: u64,
    pub waits: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TickBacktestReport {
    pub ticks: u64,
    pub from_ms: TimestampMs,
    pub to_ms: TimestampMs,
    pub metrics: TickMetrics,
    pub by_strategy: BTreeMap<String, TickMetrics>,
    pub by_hour: BTreeMap<u32, TickMetrics>,
    pub by_exit: BTreeMap<String, u32>,
    pub trades: Vec<TickTrade>,
    pub equity: Vec<(TimestampMs, f64)>,
    pub stopped_by_risk: Option<String>,
}

pub fn metrics(trades: &[TickTrade]) -> TickMetrics {
    let mut m = TickMetrics { trades: trades.len() as u32, ..Default::default() };
    let (mut gp, mut gl, mut eq, mut peak) = (0.0, 0.0, 0.0f64, 0.0f64);
    let mut hold = 0.0;
    for t in trades {
        m.gross_profit += t.gross;
        m.net_profit += t.net;
        m.costs += t.commission + t.spread_cost + t.slippage_cost;
        m.slippage += t.slippage_cost;
        hold += (t.exit_ts - t.entry_ts) as f64;
        if t.net > 0.0 {
            m.wins += 1;
            gp += t.net;
        } else {
            gl += -t.net;
        }
        eq += t.net;
        peak = peak.max(eq);
        m.max_drawdown = m.max_drawdown.max(peak - eq);
    }
    if m.trades > 0 {
        let n = m.trades as f64;
        m.win_rate = m.wins as f64 / n;
        m.expectancy = m.net_profit / n;
        m.avg_hold_ms = hold / n;
        m.avg_win = if m.wins > 0 { gp / m.wins as f64 } else { 0.0 };
        let losses = m.trades - m.wins;
        m.avg_loss = if losses > 0 { -gl / losses as f64 } else { 0.0 };
        m.profit_factor = if gl > 0.0 { Some(gp / gl) } else { None };
    }
    m
}

struct Open {
    strategy_id: String,
    side: Side,
    decision_ts: TimestampMs,
    entry_ts: TimestampMs,
    entry: f64,
    tp: f64,
    sl: f64,
    spread_at_entry: f64,
    mfe: f64,
    mae: f64,
    features: Vec<f64>,
}

struct Pending {
    due: TimestampMs,
    side: Side,
    strategy_id: String,
    tp_points: f64,
    sl_points: f64,
    decision_ts: TimestampMs,
    features: Vec<f64>,
}

/// Replay `ticks` (sorted by time). `context` gives the market context at a time
/// (candle bias, news...) using only information available then.
#[allow(clippy::too_many_arguments)]
pub fn run(
    ticks: &[RichTick],
    strategies: &[(&dyn TickStrategy, f64)],
    fcfg: &FeatureConfig,
    fusion_cfg: &FusionConfig,
    exit_cfg: &ExitConfig,
    cfg: &TickBacktestConfig,
    context: &dyn Fn(TimestampMs) -> MarketContext,
) -> TickBacktestReport {
    let mut rep = TickBacktestReport { ticks: ticks.len() as u64, from_ms: ticks.first().map(|t| t.ts_ms).unwrap_or(0), to_ms: ticks.last().map(|t| t.ts_ms).unwrap_or(0), ..Default::default() };
    let mut ws = TickWindows::new(fcfg.clone(), cfg.point);
    let mut open: Option<Open> = None;
    let mut pending: Option<Pending> = None;
    let mut last_decision_ts = i64::MIN / 2;
    let mut equity = 0.0;
    let mut consecutive = 0u32;
    let commission_points = cfg.commission_per_lot / cfg.point_value.max(1e-12);
    let pv = cfg.point_value * cfg.volume;

    // M1 candle in progress (Bid), rebuilt from the replayed ticks exactly as the live engine does.
    let mut forming: Option<crate::indic::CtxBar> = None;
    for t in ticks {
        let minute = t.ts_ms.div_euclid(60_000) * 60_000;
        forming = match forming {
            Some(mut c) if c.open_ts == minute => {
                c.high = c.high.max(t.bid);
                c.low = c.low.min(t.bid);
                c.close = t.bid;
                Some(c)
            }
            _ => Some(crate::indic::CtxBar { open_ts: minute, open: t.bid, high: t.bid, low: t.bid, close: t.bid }),
        };
        ws.push(t);
        let Some(f) = ws.features() else { continue };
        // fill a pending entry after the latency
        if let Some(p) = pending.as_ref().filter(|p| t.ts_ms >= p.due) {
            let s = p.side.sign();
            let raw = if p.side == Side::Buy { t.ask } else { t.bid };
            let entry = raw + s * cfg.slippage_points * cfg.point;
            open = Some(Open {
                strategy_id: p.strategy_id.clone(),
                side: p.side,
                decision_ts: p.decision_ts,
                entry_ts: t.ts_ms,
                entry,
                tp: entry + s * p.tp_points * cfg.point,
                sl: entry - s * p.sl_points * cfg.point,
                spread_at_entry: f.spread_points,
                mfe: 0.0,
                mae: 0.0,
                features: p.features.clone(),
            });
            pending = None;
        }
        if let Some(o) = open.as_mut() {
            let s = o.side.sign();
            let px = if o.side == Side::Buy { t.bid } else { t.ask };
            let gain = (px - o.entry) * s / cfg.point;
            o.mfe = o.mfe.max(gain);
            o.mae = o.mae.min(gain);
            let hit_tp = (px - o.tp) * s >= 0.0;
            let hit_sl = (px - o.sl) * s <= 0.0;
            let mut close: Option<(f64, String)> = if hit_sl {
                Some((o.sl - s * cfg.slippage_points * cfg.point, "SL".into()))
            } else if hit_tp {
                Some((o.tp, "TP".into()))
            } else {
                None
            };
            if close.is_none() && cfg.exit_intelligence {
                let ps = PositionState {
                    ticket: 0,
                    side: o.side,
                    entry: o.entry,
                    open_ts: o.entry_ts,
                    point: cfg.point,
                    tp: o.tp,
                    sl: o.sl,
                    virtual_sl_points: 0.0,
                    cost_points: o.spread_at_entry + commission_points,
                    entry_spread_points: o.spread_at_entry,
                    mfe_points: o.mfe,
                    partial_done: true,
                    last_tick_recv_ms: t.ts_ms,
                };
                let d = exit::assess(&ps, &f, t.ts_ms, exit_cfg);
                match d.action {
                    a if a.closes() => close = Some((px - s * cfg.slippage_points * cfg.point, a.label().to_string())),
                    ExitAction::SecureProfit => {
                        if let Some(l) = d.new_level {
                            o.sl = l;
                        }
                    }
                    ExitAction::AdjustTp => {
                        if let Some(l) = d.new_level {
                            o.tp = l;
                        }
                    }
                    _ => {}
                }
            }
            if let Some((exit_px, why)) = close {
                let gross = (exit_px - o.entry) * s / cfg.point * pv;
                let commission = cfg.commission_per_lot * cfg.volume;
                let slip = 2.0 * cfg.slippage_points * pv;
                let spread_cost = o.spread_at_entry * pv;
                let net = gross - commission;
                let hour = ((o.entry_ts.rem_euclid(86_400_000)) / 3_600_000) as u32;
                rep.trades.push(TickTrade {
                    strategy_id: o.strategy_id.clone(),
                    side: o.side,
                    decision_ts: o.decision_ts,
                    entry_ts: o.entry_ts,
                    exit_ts: t.ts_ms,
                    entry: o.entry,
                    exit: exit_px,
                    gross,
                    commission,
                    slippage_cost: slip,
                    spread_cost,
                    net,
                    mfe_points: o.mfe,
                    mae_points: o.mae,
                    exit_reason: why.clone(),
                    hour_utc: hour,
                    features: o.features.clone(),
                });
                *rep.by_exit.entry(why).or_default() += 1;
                equity += net;
                rep.equity.push((t.ts_ms, equity));
                consecutive = if net > 0.0 { 0 } else { consecutive + 1 };
                open = None;
                if cfg.max_consecutive_losses > 0 && consecutive >= cfg.max_consecutive_losses && rep.stopped_by_risk.is_none() {
                    rep.stopped_by_risk = Some(format!("{consecutive} pertes consécutives à {}", t.ts_ms));
                }
                if cfg.max_total_loss > 0.0 && equity <= -cfg.max_total_loss && rep.stopped_by_risk.is_none() {
                    rep.stopped_by_risk = Some(format!("perte maximale {:.2} atteinte à {}", cfg.max_total_loss, t.ts_ms));
                }
            }
            continue;
        }
        if pending.is_some() || rep.stopped_by_risk.is_some() || t.ts_ms - last_decision_ts < fusion_cfg.min_interval_ms {
            continue;
        }
        let ctx = MarketContext { commission_points, slippage_points: cfg.slippage_points, forming_m1: forming, ..context(t.ts_ms) };
        let d = fusion::decide("BT", &f, &ctx, strategies, fusion_cfg);
        rep.metrics.decisions += 1;
        match d.action {
            DecisionAction::Wait => rep.metrics.waits += 1,
            a => {
                last_decision_ts = t.ts_ms;
                pending = Some(Pending {
                    due: t.ts_ms + cfg.latency_ms,
                    side: a.side().expect("buy or sell"),
                    strategy_id: d.strategy_id.clone().unwrap_or_default(),
                    tp_points: d.tp_points,
                    sl_points: d.sl_points,
                    decision_ts: t.ts_ms,
                    features: feature_vector(&f),
                });
            }
        }
    }
    let (decisions, waits) = (rep.metrics.decisions, rep.metrics.waits);
    rep.metrics = metrics(&rep.trades);
    rep.metrics.decisions = decisions;
    rep.metrics.waits = waits;
    let mut by: BTreeMap<String, Vec<TickTrade>> = BTreeMap::new();
    let mut hours: BTreeMap<u32, Vec<TickTrade>> = BTreeMap::new();
    for t in &rep.trades {
        by.entry(t.strategy_id.clone()).or_default().push(t.clone());
        hours.entry(t.hour_utc).or_default().push(t.clone());
    }
    rep.by_strategy = by.into_iter().map(|(k, v)| (k, metrics(&v))).collect();
    rep.by_hour = hours.into_iter().map(|(k, v)| (k, metrics(&v))).collect();
    rep
}

fn feature_vector(f: &TickFeatures) -> Vec<f64> {
    f.vector()
}

/// In-sample / out-of-sample and walk-forward evaluation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub in_sample: TickMetrics,
    pub out_of_sample: TickMetrics,
    pub folds: Vec<TickMetrics>,
    /// Standard deviation of the per-fold expectancy (lower = more stable).
    pub fold_expectancy_std: f64,
    /// Share of folds with a positive net result.
    pub positive_folds: f64,
    /// Out-of-sample expectancy under harsher costs (×1.5 commission, ×2 slippage, ×2 latency).
    pub stressed_oos_expectancy: f64,
    pub verdict: String,
}

#[allow(clippy::too_many_arguments)]
pub fn validate(
    ticks: &[RichTick],
    strategies: &[(&dyn TickStrategy, f64)],
    fcfg: &FeatureConfig,
    fusion_cfg: &FusionConfig,
    exit_cfg: &ExitConfig,
    cfg: &TickBacktestConfig,
    folds: usize,
    context: &dyn Fn(TimestampMs) -> MarketContext,
) -> ValidationReport {
    let mut v = ValidationReport::default();
    if ticks.len() < 100 {
        v.verdict = "historique insuffisant (moins de 100 ticks)".into();
        return v;
    }
    let cut = ticks.len() * 7 / 10;
    v.in_sample = run(&ticks[..cut], strategies, fcfg, fusion_cfg, exit_cfg, cfg, context).metrics;
    v.out_of_sample = run(&ticks[cut..], strategies, fcfg, fusion_cfg, exit_cfg, cfg, context).metrics;
    let folds = folds.clamp(2, 20);
    let size = ticks.len() / folds;
    for k in 0..folds {
        let end = if k == folds - 1 { ticks.len() } else { (k + 1) * size };
        v.folds.push(run(&ticks[k * size..end], strategies, fcfg, fusion_cfg, exit_cfg, cfg, context).metrics);
    }
    let ex: Vec<f64> = v.folds.iter().filter(|m| m.trades > 0).map(|m| m.expectancy).collect();
    if !ex.is_empty() {
        let mean = ex.iter().sum::<f64>() / ex.len() as f64;
        v.fold_expectancy_std = (ex.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / ex.len() as f64).sqrt();
    }
    v.positive_folds = v.folds.iter().filter(|m| m.net_profit > 0.0).count() as f64 / folds as f64;
    let stressed = TickBacktestConfig { commission_per_lot: cfg.commission_per_lot * 1.5, slippage_points: cfg.slippage_points * 2.0, latency_ms: cfg.latency_ms * 2, ..cfg.clone() };
    v.stressed_oos_expectancy = run(&ticks[cut..], strategies, fcfg, fusion_cfg, exit_cfg, &stressed, context).metrics.expectancy;
    v.verdict = if v.out_of_sample.trades < 30 {
        format!("NON CONCLUANT: {} transactions hors échantillon (minimum 30)", v.out_of_sample.trades)
    } else if v.out_of_sample.expectancy <= 0.0 {
        "REJETÉ: espérance nette hors échantillon négative ou nulle".into()
    } else if v.stressed_oos_expectancy <= 0.0 {
        "FRAGILE: positif hors échantillon mais négatif avec des coûts plus élevés".into()
    } else if v.positive_folds < 0.6 {
        format!("INSTABLE: seulement {:.0} % des périodes positives", v.positive_folds * 100.0)
    } else if v.in_sample.expectancy > 0.0 && v.out_of_sample.expectancy < 0.3 * v.in_sample.expectancy {
        "SUR-APPRENTISSAGE PROBABLE: le hors-échantillon perd plus de 70 % de l'espérance".into()
    } else {
        "VALIDÉ (recherche): positif hors échantillon, robuste aux coûts, stable".into()
    };
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strategies::{default_tick_strategies, TickMomentum};

    /// Deterministic synthetic stream: alternating trending and noisy phases.
    fn synthetic(n: usize) -> Vec<RichTick> {
        let mut out = Vec::with_capacity(n);
        let mut mid = 110_000.0;
        let mut ts = 1_700_000_000_000i64;
        let mut seed = 42u64;
        for i in 0..n {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let r = ((seed >> 33) as f64 / (1u64 << 31) as f64) - 0.5; // −0.5..0.5
            let phase = (i / 300) % 2;
            mid += if phase == 0 { 0.6 + r } else { 2.0 * r };
            ts += 80 + ((seed >> 20) % 60) as i64;
            let bid = (mid - 1.0) * 0.00001;
            out.push(RichTick::basic(ts, bid, bid + 0.00002));
        }
        out
    }

    #[test]
    fn replay_is_deterministic_and_accounts_costs() {
        let ticks = synthetic(6_000);
        let s = TickMomentum::default();
        let strategies: Vec<(&dyn TickStrategy, f64)> = vec![(&s, 1.0)];
        let ctx = |_: TimestampMs| MarketContext::default();
        let cfg = TickBacktestConfig { commission_per_lot: 0.5, ..Default::default() };
        // cost filter off so that only the costs differ between the two cost scenarios
        let fusion = FusionConfig { min_target_cost_ratio: 1.0, ..Default::default() };
        let a = run(&ticks, &strategies, &FeatureConfig::default(), &fusion, &ExitConfig::default(), &cfg, &ctx);
        let b = run(&ticks, &strategies, &FeatureConfig::default(), &fusion, &ExitConfig::default(), &cfg, &ctx);
        assert_eq!(a, b);
        assert!(a.metrics.trades > 5, "{:?}", a.metrics);
        for t in &a.trades {
            assert!((t.net - (t.gross - t.commission)).abs() < 1e-9);
            assert!(t.entry_ts >= t.decision_ts + cfg.latency_ms);
            assert!(t.exit_ts >= t.entry_ts);
            assert_eq!(t.features.len(), TickFeatures::vector_names().len());
        }
        assert!((a.metrics.net_profit - a.trades.iter().map(|t| t.net).sum::<f64>()).abs() < 1e-6);
        assert!(a.metrics.waits > 0);
        // higher costs can only lower the result
        let costly = TickBacktestConfig { commission_per_lot: 5.0, ..cfg };
        let c = run(&ticks, &strategies, &FeatureConfig::default(), &fusion, &ExitConfig::default(), &costly, &ctx);
        assert!(c.metrics.trades > 0);
        assert!(c.metrics.net_profit < a.metrics.net_profit);
    }

    #[test]
    fn validation_reports_folds_and_a_verdict() {
        let ticks = synthetic(8_000);
        let all = default_tick_strategies();
        let refs: Vec<(&dyn TickStrategy, f64)> = all.iter().map(|s| (s.as_ref(), 1.0)).collect();
        let ctx = |_: TimestampMs| MarketContext::default();
        let v = validate(&ticks, &refs, &FeatureConfig::default(), &FusionConfig::default(), &ExitConfig::default(), &TickBacktestConfig::default(), 4, &ctx);
        assert_eq!(v.folds.len(), 4);
        assert!(!v.verdict.is_empty());
        assert!(validate(&ticks[..50], &refs, &FeatureConfig::default(), &FusionConfig::default(), &ExitConfig::default(), &TickBacktestConfig::default(), 4, &ctx).verdict.contains("insuffisant"));
    }

    /// Always sells: loses in the trending phases of the synthetic stream.
    struct AlwaysSell;
    impl TickStrategy for AlwaysSell {
        fn id(&self) -> &'static str { "always_sell" }
        fn name(&self) -> &'static str { "test" }
        fn description(&self) -> &'static str { "test" }
        fn params(&self) -> serde_json::Value { serde_json::json!({}) }
        fn set_params(&mut self, _: &serde_json::Value) -> Result<(), String> { Ok(()) }
        fn evaluate(&self, _: &TickFeatures, _: &MarketContext) -> Option<crate::TickSignal> {
            Some(crate::TickSignal { strategy_id: "always_sell".into(), side: Side::Sell, strength: 1.0, tp_points: 30.0, sl_points: 5.0, reason: "test".into(), evidence: vec![], invalidation: "-".into() })
        }
    }

    #[test]
    fn risk_limit_stops_new_entries() {
        let ticks = synthetic(6_000);
        let s = AlwaysSell;
        let strategies: Vec<(&dyn TickStrategy, f64)> = vec![(&s, 1.0)];
        let cfg = TickBacktestConfig { max_consecutive_losses: 3, exit_intelligence: false, ..Default::default() };
        let r = run(&ticks, &strategies, &FeatureConfig::default(), &FusionConfig::default(), &ExitConfig::default(), &cfg, &|_| MarketContext::default());
        assert!(r.stopped_by_risk.is_some(), "{:?}", r.metrics);
        assert!(r.trades.iter().rev().take(3).all(|t| t.net < 0.0));
        let n = r.metrics.trades;
        let unlimited = run(&ticks, &strategies, &FeatureConfig::default(), &FusionConfig::default(), &ExitConfig::default(), &TickBacktestConfig { exit_intelligence: false, ..Default::default() }, &|_| MarketContext::default());
        assert!(unlimited.metrics.trades > n);
    }
}
