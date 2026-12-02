//! Exit Intelligence: watches one open position on every tick.
//!
//! Actions: HOLD, ADJUST TP, SECURE PROFIT (stop to break-even + costs),
//! PARTIAL CLOSE, CLOSE, EMERGENCY CLOSE. Every action carries its reason.
//! The virtual stop (when the classic broker stop is disabled) lives here; the
//! broker always keeps a wider emergency stop, so a position is never unlimited.

use crate::features::TickFeatures;
use aegis_types::{Side, TimestampMs};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ExitConfig {
    /// Take a small profit when momentum turns against the position and the net gain
    /// (after costs) is at least this many points.
    pub secure_min_net_points: f64,
    /// After the favourable excursion reached `giveback_arm_points`, close when the
    /// position has given back this share of it (and is still net positive).
    pub giveback_arm_points: f64,
    pub giveback_ratio: f64,
    /// Close a non-profitable position after this time (ms); any position after twice it.
    pub max_hold_ms: i64,
    /// Close in profit when the spread z-score exceeds this (liquidity leaving).
    pub spread_exit_z: f64,
    /// Emergency close when the spread exceeds this many times the spread at entry.
    pub emergency_spread_ratio: f64,
    /// Data older than this (ms) with an open position → emergency close.
    pub stale_data_ms: i64,
    /// Move the stop to break-even + costs once the gain reaches this share of the target.
    pub breakeven_at_target_share: f64,
    /// Close half the position once the gain reaches this share of the target (0 = never).
    pub partial_at_target_share: f64,
    /// Extend the target by this share when momentum is strong close to it (0 = never).
    pub tp_extend_share: f64,
}

impl Default for ExitConfig {
    fn default() -> Self {
        ExitConfig {
            secure_min_net_points: 2.0,
            giveback_arm_points: 6.0,
            giveback_ratio: 0.5,
            max_hold_ms: 120_000,
            spread_exit_z: 4.0,
            emergency_spread_ratio: 5.0,
            stale_data_ms: 15_000,
            breakeven_at_target_share: 0.6,
            partial_at_target_share: 0.0,
            tp_extend_share: 0.0,
        }
    }
}

impl ExitConfig {
    pub fn validate(&self) -> Result<(), String> {
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
        if !ok(self.secure_min_net_points, 0.0, 10_000.0) || !ok(self.giveback_arm_points, 0.0, 10_000.0) || !ok(self.giveback_ratio, 0.05, 1.0) {
            return Err("tick.exit: sécurisation invalide".into());
        }
        if !(1_000..=86_400_000).contains(&self.max_hold_ms) || !(1_000..=600_000).contains(&self.stale_data_ms) {
            return Err("tick.exit: durées invalides".into());
        }
        if !ok(self.spread_exit_z, 0.5, 50.0) || !ok(self.emergency_spread_ratio, 1.5, 100.0) {
            return Err("tick.exit: seuils de spread invalides".into());
        }
        if !ok(self.breakeven_at_target_share, 0.0, 1.0) || !ok(self.partial_at_target_share, 0.0, 1.0) || !ok(self.tp_extend_share, 0.0, 2.0) {
            return Err("tick.exit: parts de la cible invalides".into());
        }
        Ok(())
    }
}

/// What the exit engine needs to know about a position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionState {
    pub ticket: i64,
    pub side: Side,
    pub entry: f64,
    pub open_ts: TimestampMs,
    pub point: f64,
    /// Current broker take-profit (0 = none).
    pub tp: f64,
    /// Current broker stop (0 = none).
    pub sl: f64,
    /// Virtual stop distance in points when the classic stop is disabled (0 = none).
    pub virtual_sl_points: f64,
    /// Round-trip costs in points (spread at entry + commission).
    pub cost_points: f64,
    /// Spread at entry in points.
    pub entry_spread_points: f64,
    /// Best favourable excursion so far, points (≥ 0).
    pub mfe_points: f64,
    pub partial_done: bool,
    /// Engine receive time of the last tick, to detect a frozen feed.
    pub last_tick_recv_ms: TimestampMs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExitAction {
    Hold,
    AdjustTp,
    SecureProfit,
    PartialClose,
    Close,
    EmergencyClose,
}

impl ExitAction {
    pub fn label(self) -> &'static str {
        match self {
            ExitAction::Hold => "HOLD",
            ExitAction::AdjustTp => "ADJUST TP",
            ExitAction::SecureProfit => "SECURE PROFIT",
            ExitAction::PartialClose => "CLOSE PARTIAL",
            ExitAction::Close => "CLOSE",
            ExitAction::EmergencyClose => "EMERGENCY CLOSE",
        }
    }
    pub fn closes(self) -> bool {
        matches!(self, ExitAction::Close | ExitAction::EmergencyClose)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExitDecision {
    pub ticket: i64,
    pub ts_ms: TimestampMs,
    pub action: ExitAction,
    pub reason: String,
    /// New stop (SECURE PROFIT) or new target (ADJUST TP), price.
    pub new_level: Option<f64>,
    /// Current gain, points (gross, before costs).
    pub gain_points: f64,
    pub net_points: f64,
    pub mfe_points: f64,
}

/// Assess one position at the latest tick. `now` is the engine clock.
pub fn assess(p: &PositionState, f: &TickFeatures, now: TimestampMs, cfg: &ExitConfig) -> ExitDecision {
    let point = if p.point > 0.0 { p.point } else { 1e-5 };
    let exit_price = if p.side == Side::Buy { f.bid } else { f.ask };
    let s = p.side.sign();
    let gain = (exit_price - p.entry) * s / point;
    let mfe = p.mfe_points.max(gain);
    // Exit at market pays the spread already included in `exit_price`; costs here are commission + entry spread share.
    let net = gain - (p.cost_points - p.entry_spread_points).max(0.0);
    let held = now - p.open_ts;
    let mk = |action, reason: String, new_level| ExitDecision { ticket: p.ticket, ts_ms: f.ts_ms, action, reason, new_level, gain_points: gain, net_points: net, mfe_points: mfe };
    let target_pts = if p.tp > 0.0 { (p.tp - p.entry).abs() / point } else { 0.0 };

    // ---- emergencies first
    if now - p.last_tick_recv_ms > cfg.stale_data_ms {
        return mk(ExitAction::EmergencyClose, format!("flux de prix figé depuis {} s avec une position ouverte", (now - p.last_tick_recv_ms) / 1000), None);
    }
    if p.virtual_sl_points > 0.0 && gain <= -p.virtual_sl_points {
        return mk(ExitAction::EmergencyClose, format!("stop virtuel atteint ({gain:.1} pts ≤ −{:.1})", p.virtual_sl_points), None);
    }
    if p.entry_spread_points > 0.0 && f.spread_points > cfg.emergency_spread_ratio * p.entry_spread_points.max(1.0) && net < 0.0 {
        return mk(ExitAction::EmergencyClose, format!("spread {:.1} pts, {:.1} fois celui de l'entrée, position en perte", f.spread_points, f.spread_points / p.entry_spread_points.max(1.0)), None);
    }
    let w05 = f.w(500);
    let w2 = f.w(2_000);
    let against = w05.velocity * s < 0.0 && w05.imbalance * s <= -0.3 && w2.velocity * s <= 0.0;

    // ---- protect what is earned
    if net >= cfg.secure_min_net_points && against {
        return mk(ExitAction::Close, format!("momentum retourné ({:+.1} pts/s sur 500 ms): gain net {net:.1} pts sécurisé", w05.velocity), None);
    }
    if mfe >= cfg.giveback_arm_points && gain <= mfe * (1.0 - cfg.giveback_ratio) && net > 0.0 {
        return mk(ExitAction::Close, format!("{:.0} % du meilleur gain ({mfe:.1} pts) rendu: clôture à {net:.1} pts nets", (1.0 - gain / mfe) * 100.0), None);
    }
    if f.spread_z > cfg.spread_exit_z && net > 0.0 {
        return mk(ExitAction::Close, format!("élargissement du spread ({:.1} écarts-types) avec un gain net de {net:.1} pts", f.spread_z), None);
    }
    if held > 2 * cfg.max_hold_ms {
        return mk(ExitAction::Close, format!("durée maximale dépassée ({} s)", held / 1000), None);
    }
    if held > cfg.max_hold_ms && net <= 0.0 {
        return mk(ExitAction::Close, format!("aucun gain après {} s: le scénario ne s'est pas réalisé", held / 1000), None);
    }
    if target_pts > 0.0 {
        if cfg.partial_at_target_share > 0.0 && !p.partial_done && gain >= cfg.partial_at_target_share * target_pts && net > 0.0 {
            return mk(ExitAction::PartialClose, format!("{:.0} % de la cible atteinte: clôture partielle", gain / target_pts * 100.0), None);
        }
        let be = p.entry + s * (p.cost_points.max(0.0) + 0.5) * point;
        let stop_below_be = p.sl <= 0.0 || (p.sl - be) * s < -0.5 * point;
        if cfg.breakeven_at_target_share > 0.0 && gain >= cfg.breakeven_at_target_share * target_pts && stop_below_be && (exit_price - be) * s > f.spread_points * point {
            return mk(ExitAction::SecureProfit, format!("{:.0} % de la cible: stop porté au point mort + coûts", gain / target_pts * 100.0), Some(be));
        }
        let strong = w2.velocity * s > 0.0 && w2.imbalance * s >= 0.5 && w05.velocity * s > 0.0;
        if cfg.tp_extend_share > 0.0 && strong && gain >= 0.85 * target_pts {
            let new_tp = p.tp + s * cfg.tp_extend_share * target_pts * point;
            return mk(ExitAction::AdjustTp, format!("momentum fort près de la cible ({:+.1} pts/s): cible prolongée", w2.velocity), Some(new_tp));
        }
    }
    mk(ExitAction::Hold, format!("gain {gain:+.1} pts (net {net:+.1}), meilleur {mfe:.1}, momentum {:+.1} pts/s", w2.velocity), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{FeatureConfig, TickWindows};
    use crate::RichTick;

    fn feats(mids: &[f64], spread: f64) -> TickFeatures {
        let mut ws = TickWindows::new(FeatureConfig::default(), 0.00001);
        let mut ts = 1_000_000;
        for m in mids {
            ts += 100;
            let bid = m * 0.00001 - spread / 2.0 * 0.00001;
            ws.push(&RichTick::basic(ts, bid, bid + spread * 0.00001));
        }
        ws.features().unwrap()
    }

    fn pos(entry_mid: f64) -> PositionState {
        PositionState {
            ticket: 7,
            side: Side::Buy,
            entry: entry_mid * 0.00001 + 0.00001,
            open_ts: 1_000_000,
            point: 0.00001,
            tp: (entry_mid + 20.0) * 0.00001,
            sl: (entry_mid - 30.0) * 0.00001,
            virtual_sl_points: 0.0,
            cost_points: 3.0,
            entry_spread_points: 2.0,
            mfe_points: 0.0,
            partial_done: false,
            last_tick_recv_ms: 1_005_000,
        }
    }

    #[test]
    fn takes_a_small_profit_when_momentum_turns() {
        let mut v: Vec<f64> = (0..40).map(|i| 110_000.0 + i as f64 * 0.5).collect(); // up to +19.5
        v.extend((0..12).map(|i| 110_019.0 - i as f64)); // turning down to +8
        let f = feats(&v, 2.0);
        let d = assess(&pos(110_000.0), &f, 1_005_000, &ExitConfig::default());
        assert_eq!(d.action, ExitAction::Close, "{}", d.reason);
        assert!(d.net_points >= 2.0);
    }

    #[test]
    fn virtual_stop_and_frozen_feed_are_emergencies() {
        let v: Vec<f64> = (0..40).map(|i| 110_000.0 - i as f64).collect();
        let f = feats(&v, 2.0);
        let mut p = pos(110_000.0);
        p.virtual_sl_points = 10.0;
        assert_eq!(assess(&p, &f, 1_005_000, &ExitConfig::default()).action, ExitAction::EmergencyClose);
        p.virtual_sl_points = 0.0;
        let d = assess(&p, &f, 1_005_000 + 60_000, &ExitConfig::default());
        assert_eq!(d.action, ExitAction::EmergencyClose);
        assert!(d.reason.contains("figé"));
    }

    #[test]
    fn breakeven_then_hold() {
        let v: Vec<f64> = (0..30).map(|i| 110_000.0 + i as f64 * 0.5).collect(); // +14.5 of 20 target
        let f = feats(&v, 2.0);
        let d = assess(&pos(110_000.0), &f, 1_004_000, &ExitConfig::default());
        assert_eq!(d.action, ExitAction::SecureProfit, "{}", d.reason);
        let mut p = pos(110_000.0);
        p.sl = d.new_level.unwrap();
        assert_eq!(assess(&p, &f, 1_004_000, &ExitConfig::default()).action, ExitAction::Hold);
    }

    #[test]
    fn time_stop_closes_a_stalled_position() {
        let v: Vec<f64> = vec![110_000.0; 40];
        let f = feats(&v, 2.0);
        let mut p = pos(110_000.0);
        p.open_ts = 0;
        p.last_tick_recv_ms = 1_004_000;
        let d = assess(&p, &f, 1_004_000, &ExitConfig::default());
        assert_eq!(d.action, ExitAction::Close);
    }
}
