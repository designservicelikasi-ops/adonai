//! Candle indicators used as SECONDARY context by the tick strategies (V1, V3–V6 and the
//! user's rule strategies): EMA, RSI (Wilder), ATR, momentum normalised by the ATR, range.
//!
//! They only read CLOSED candles handed over in [`crate::fusion::MarketContext::bars`]
//! (oldest first): no candle that was still forming at decision time is ever used, so a
//! backtest cannot look into the future through them.

use serde::{Deserialize, Serialize};

/// One closed candle of the context timeframe.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CtxBar {
    pub open_ts: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
}

/// Exponential moving average of the closes (seeded with the simple mean of the first
/// `period` values). `None` when fewer than `period` closes are known.
pub fn ema(bars: &[CtxBar], period: usize) -> Option<f64> {
    ema_last_two(bars, period).map(|(_, last)| last)
}

/// (previous, last) EMA values, for the slope.
pub fn ema_last_two(bars: &[CtxBar], period: usize) -> Option<(f64, f64)> {
    if period == 0 || bars.len() < period + 1 {
        return None;
    }
    let k = 2.0 / (period as f64 + 1.0);
    let mut e = bars[..period].iter().map(|b| b.close).sum::<f64>() / period as f64;
    let mut prev = e;
    for b in &bars[period..] {
        prev = e;
        e = b.close * k + e * (1.0 - k);
    }
    finite2(prev, e)
}

/// Wilder RSI in [0, 100]. `None` when fewer than `period + 1` closes are known.
pub fn rsi(bars: &[CtxBar], period: usize) -> Option<f64> {
    if period == 0 || bars.len() < period + 1 {
        return None;
    }
    let (mut gain, mut loss) = (0.0, 0.0);
    for w in bars[..=period].windows(2) {
        let d = w[1].close - w[0].close;
        if d > 0.0 {
            gain += d;
        } else {
            loss -= d;
        }
    }
    let n = period as f64;
    let (mut ag, mut al) = (gain / n, loss / n);
    for w in bars[period..].windows(2) {
        let d = w[1].close - w[0].close;
        ag = (ag * (n - 1.0) + d.max(0.0)) / n;
        al = (al * (n - 1.0) + (-d).max(0.0)) / n;
    }
    let r = if al <= 0.0 {
        if ag <= 0.0 {
            50.0
        } else {
            100.0
        }
    } else {
        100.0 - 100.0 / (1.0 + ag / al)
    };
    r.is_finite().then_some(r)
}

/// Average true range (simple mean of the last `period` true ranges), in price units.
pub fn atr(bars: &[CtxBar], period: usize) -> Option<f64> {
    if period == 0 || bars.len() < period + 1 {
        return None;
    }
    let tail = &bars[bars.len() - period - 1..];
    let tr: f64 = tail.windows(2).map(|w| (w[1].high - w[1].low).max((w[1].high - w[0].close).abs()).max((w[1].low - w[0].close).abs())).sum();
    let a = tr / period as f64;
    (a.is_finite() && a > 0.0).then_some(a)
}

/// (last close − close `n` candles earlier) / ATR(14): a dimensionless momentum.
pub fn momentum_atr(bars: &[CtxBar], n: usize, atr_period: usize) -> Option<f64> {
    if n == 0 || bars.len() < n + 1 {
        return None;
    }
    let a = atr(bars, atr_period)?;
    let last = bars[bars.len() - 1].close;
    let past = bars[bars.len() - 1 - n].close;
    let m = (last - past) / a;
    m.is_finite().then_some(m)
}

/// (high, low) of the last `n` candles.
pub fn range(bars: &[CtxBar], n: usize) -> Option<(f64, f64)> {
    if n == 0 || bars.len() < n {
        return None;
    }
    let tail = &bars[bars.len() - n..];
    let hi = tail.iter().map(|b| b.high).fold(f64::MIN, f64::max);
    let lo = tail.iter().map(|b| b.low).fold(f64::MAX, f64::min);
    (hi.is_finite() && lo.is_finite() && hi >= lo).then_some((hi, lo))
}

fn finite2(a: f64, b: f64) -> Option<(f64, f64)> {
    (a.is_finite() && b.is_finite()).then_some((a, b))
}

/// Regime read from the candles alone (used by V6 and shown in explanations).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandleRegime {
    TrendUp,
    TrendDown,
    Range,
    HighVolatility,
    Unknown,
}

impl CandleRegime {
    pub fn label(self) -> &'static str {
        match self {
            CandleRegime::TrendUp => "tendance haussière",
            CandleRegime::TrendDown => "tendance baissière",
            CandleRegime::Range => "range",
            CandleRegime::HighVolatility => "forte volatilité",
            CandleRegime::Unknown => "indéterminé (historique insuffisant ou mixte)",
        }
    }
}

/// Thresholds of [`classify`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RegimeParams {
    pub ema_fast: usize,
    pub ema_slow: usize,
    /// |EMA fast − EMA slow| / ATR above this = trend.
    pub trend_gap_atr: f64,
    /// (high − low of `range_bars`) / ATR below this, with no trend = range.
    pub range_width_atr: f64,
    pub range_bars: usize,
    /// ATR(14) / ATR(range_bars) above this = high volatility.
    pub high_vol_ratio: f64,
}

impl Default for RegimeParams {
    fn default() -> Self {
        RegimeParams { ema_fast: 8, ema_slow: 21, trend_gap_atr: 0.25, range_width_atr: 8.0, range_bars: 30, high_vol_ratio: 1.8 }
    }
}

impl RegimeParams {
    pub fn validate(&self) -> Result<(), String> {
        if self.ema_fast < 2 || self.ema_slow <= self.ema_fast || self.ema_slow > 400 {
            return Err("régime: EMA rapide ≥ 2 et EMA lente > rapide (≤ 400)".into());
        }
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
        if !ok(self.trend_gap_atr, 0.0, 10.0) || !ok(self.range_width_atr, 0.5, 100.0) || !ok(self.high_vol_ratio, 1.0, 10.0) || !(5..=400).contains(&self.range_bars) {
            return Err("régime: seuils invalides".into());
        }
        Ok(())
    }
}

/// Candle regime and the figures it was read from (ema gap in ATR, range width in ATR).
pub fn classify(bars: &[CtxBar], p: &RegimeParams) -> (CandleRegime, String) {
    let (Some(fast), Some(slow), Some(a14)) = (ema(bars, p.ema_fast), ema(bars, p.ema_slow), atr(bars, 14)) else {
        return (CandleRegime::Unknown, format!("{} bougies: historique insuffisant", bars.len()));
    };
    let gap = (fast - slow) / a14;
    let long_atr = atr(bars, p.range_bars.min(bars.len().saturating_sub(1)).max(1)).unwrap_or(a14);
    let vol_ratio = a14 / long_atr;
    let width = range(bars, p.range_bars).map(|(h, l)| (h - l) / a14).unwrap_or(f64::INFINITY);
    let detail = format!("écart EMA{}/EMA{} = {gap:+.2} ATR, largeur {} bougies = {width:.1} ATR, ATR14/ATR{} = {vol_ratio:.2}", p.ema_fast, p.ema_slow, p.range_bars, p.range_bars);
    let r = if vol_ratio >= p.high_vol_ratio {
        CandleRegime::HighVolatility
    } else if gap >= p.trend_gap_atr {
        CandleRegime::TrendUp
    } else if gap <= -p.trend_gap_atr {
        CandleRegime::TrendDown
    } else if width <= p.range_width_atr {
        CandleRegime::Range
    } else {
        CandleRegime::Unknown
    };
    (r, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn bars_from(closes: &[f64]) -> Vec<CtxBar> {
        let mut prev = closes[0];
        closes
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let b = CtxBar { open_ts: i as i64 * 60_000, open: prev, high: c.max(prev) + 0.00005, low: c.min(prev) - 0.00005, close: c };
                prev = c;
                b
            })
            .collect()
    }

    #[test]
    fn ema_rsi_atr_match_hand_computations() {
        // Constant series: EMA = value, RSI neutral 50, ATR = high-low.
        let flat = bars_from(&[1.1; 40]);
        assert!((ema(&flat, 8).unwrap() - 1.1).abs() < 1e-12);
        assert_eq!(rsi(&flat, 14), Some(50.0));
        assert!((atr(&flat, 14).unwrap() - 0.0001).abs() < 1e-12);
        // Strictly rising: RSI 100, fast EMA above slow EMA.
        let up: Vec<f64> = (0..60).map(|i| 1.1 + i as f64 * 0.0001).collect();
        let b = bars_from(&up);
        assert_eq!(rsi(&b, 14), Some(100.0));
        assert!(ema(&b, 8).unwrap() > ema(&b, 21).unwrap());
        assert!(momentum_atr(&b, 5, 14).unwrap() > 0.0);
        // EMA(3) of 1,2,3,4: seed mean(1,2,3)=2, then 4*0.5+2*0.5 = 3.
        let small = bars_from(&[1.0, 2.0, 3.0, 4.0]);
        assert!((ema(&small, 3).unwrap() - 3.0).abs() < 1e-12);
        // Not enough data: None, never a made-up value.
        assert_eq!(ema(&small, 8), None);
        assert_eq!(rsi(&small, 14), None);
        assert_eq!(atr(&small, 14), None);
    }

    #[test]
    fn regime_classification() {
        let p = RegimeParams::default();
        let up: Vec<f64> = (0..80).map(|i| 1.1 + i as f64 * 0.0002).collect();
        assert_eq!(classify(&bars_from(&up), &p).0, CandleRegime::TrendUp);
        let down: Vec<f64> = (0..80).map(|i| 1.1 - i as f64 * 0.0002).collect();
        assert_eq!(classify(&bars_from(&down), &p).0, CandleRegime::TrendDown);
        let osc: Vec<f64> = (0..80).map(|i| 1.1 + if i % 2 == 0 { 0.0002 } else { -0.0002 }).collect();
        assert_eq!(classify(&bars_from(&osc), &p).0, CandleRegime::Range);
        assert_eq!(classify(&bars_from(&[1.1; 5]), &p).0, CandleRegime::Unknown);
    }
}
