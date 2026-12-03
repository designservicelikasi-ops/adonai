//! Is the account large enough to trade an instrument at all?
//!
//! The 2026-12-03 demo test ran on a 50 USD account: 0.5 % of risk per trade is a 0.25 USD
//! budget, and the minimum volume (0.01 lot) with a strategy stop already risks more, so every
//! signal was refused with `taille_position`. That was only visible signal by signal. This
//! check says it once, when the account connects or its balance changes, with the balance
//! that would be needed.

use aegis_risk::{per_lot_loss, RiskConfig};
use aegis_types::SymbolSpec;

/// Tightest stop of the built-in strategies, in ATR(14): `sr_rejection` (1.2 x ATR).
pub(crate) const TIGHTEST_SL_ATR: f64 = 1.2;
/// Most common stop of the built-in strategies (EMA trend, Donchian breakout, trend following).
pub(crate) const TYPICAL_SL_ATR: f64 = 2.0;
/// ATR period used by every built-in strategy.
pub(crate) const ATR_PERIOD: usize = 14;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SmallBalance {
    /// Risk budget of one trade (equity x risk per trade).
    pub budget: f64,
    /// Risk of the minimum volume with the tightest / the typical stop.
    pub min_risk_tight: f64,
    pub min_risk_typical: f64,
    /// Balance at which the minimum volume fits the budget, tightest / typical stop.
    pub needed_tight: f64,
    pub needed_typical: f64,
    /// True when even the tightest stop cannot be traded: no built-in strategy can open.
    pub blocks_all: bool,
}

/// `None` when the minimum volume with the typical stop fits the risk budget. `atr_small` is
/// ATR(14) on the smallest signal timeframe (tightest stop), `atr_big` on the largest one
/// (typical stop): the 2026-12-03 refusals had stops of 2 to 8.5 pips, the M5 ones the widest.
pub(crate) fn small_balance(spec: &SymbolSpec, cfg: &RiskConfig, equity: f64, price: f64, atr_small: f64, atr_big: f64) -> Option<SmallBalance> {
    if !(equity > 0.0 && price > 0.0 && atr_small > 0.0 && atr_big > 0.0 && spec.volume_min > 0.0 && cfg.risk_per_trade_pct > 0.0) {
        return None;
    }
    let risk_of = |sl_atr: f64, atr: f64| spec.volume_min * per_lot_loss(spec, cfg, price, price - sl_atr * atr);
    let (tight, typical) = (risk_of(TIGHTEST_SL_ATR, atr_small), risk_of(TYPICAL_SL_ATR, atr_big.max(atr_small)));
    let budget = equity * cfg.risk_per_trade_pct / 100.0;
    if budget >= typical {
        return None;
    }
    let needed = |risk: f64| risk / (cfg.risk_per_trade_pct / 100.0);
    Some(SmallBalance {
        budget,
        min_risk_tight: tight,
        min_risk_typical: typical,
        needed_tight: needed(tight),
        needed_typical: needed(typical),
        blocks_all: budget < tight,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eurusd() -> SymbolSpec {
        let mut s = aegis_simterminal::sim_spec();
        s.symbol = "EURUSD".into();
        s
    }

    #[test]
    fn fifty_dollars_cannot_trade_the_minimum_volume() {
        let spec = eurusd();
        let cfg = RiskConfig::default();
        // 5 pips of ATR on M1
        let atr = 50.0 * spec.point;
        let one_lot_pip = spec.price_distance_value(10.0 * spec.point, 1.0);
        let r = small_balance(&spec, &cfg, 50.0, 1.1, atr, atr).expect("too small");
        assert!((r.budget - 0.25).abs() < 1e-9);
        assert!(r.blocks_all, "{r:?}");
        // the needed balance makes the budget equal to the minimum-volume risk
        assert!((r.needed_typical * cfg.risk_per_trade_pct / 100.0 - r.min_risk_typical).abs() < 1e-9);
        assert!(r.needed_tight < r.needed_typical);
        // 10 pips of stop at 0.01 lot cost 0.1 x the one-lot pip value
        assert!(r.min_risk_typical > spec.volume_min * one_lot_pip * 9.9);
        // with the needed balance, nothing is reported
        assert!(small_balance(&spec, &cfg, r.needed_typical * 1.01, 1.1, atr, atr).is_none());
        // between the two: only the tight-stop strategies can trade
        let mid = (r.needed_tight + r.needed_typical) / 2.0;
        assert!(!small_balance(&spec, &cfg, mid, 1.1, atr, atr).unwrap().blocks_all);
    }

    #[test]
    fn unknown_inputs_report_nothing() {
        let spec = eurusd();
        let cfg = RiskConfig::default();
        assert!(small_balance(&spec, &cfg, 50.0, 1.1, 0.0, 0.0005).is_none());
        assert!(small_balance(&spec, &cfg, 0.0, 1.1, 0.0005, 0.0005).is_none());
    }

    #[test]
    fn quiet_m1_does_not_hide_the_wider_m5_stops() {
        // Night of 2026-12-03: ATR M1 0.6 pip; M5 strategies use about 3 x wider stops.
        let spec = eurusd();
        let cfg = RiskConfig { commission_per_lot_round_turn: 7.0, expected_slippage_points: 2.0, ..RiskConfig::default() };
        let m1 = 6.0 * spec.point;
        assert!(small_balance(&spec, &cfg, 50.0, 1.16, m1, m1).is_none(), "M1 alone fits the 0.25 USD budget");
        let r = small_balance(&spec, &cfg, 50.0, 1.16, m1, 3.0 * m1).expect("M5 stops do not fit");
        assert!(!r.blocks_all && r.min_risk_typical > 0.25);
    }
}
