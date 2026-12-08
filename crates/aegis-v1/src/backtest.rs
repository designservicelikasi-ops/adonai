//! V1 backtest on archived ticks, with the SAME code as live (`SignalEngine` + `decide`),
//! replayed tick by tick on a simulated account.
//!
//! - Entry at the price of the tick that triggered the decision: Ask for BUY, Bid for SELL
//!   (the real spread of that tick is paid). Execution latency is not simulated.
//! - Take-profit only, no individual stop: a BUY closes when Bid ≥ TP, a SELL when Ask ≤ TP,
//!   at the TP price. Nothing else closes a position.
//! - 5 positions, 10-minute re-entry, global protections: exactly the live rules. Data age
//!   (replay) does not apply to an archive; the delay after the end of the window does.
//! - Commission per lot (round turn) charged at entry; swap per lot and per night (account
//!   currency, from the instrument sheet) at each rollover, triple on Wednesday — the rollover
//!   hour of the broker is a parameter (an approximation, said in the report).
//! - Positions still open at the end are NOT closed: they are reported open, valued at the last
//!   price (floating result shown apart from the realised one).
//! - Holes of the archive split the data into continuous segments, each simulated on a fresh
//!   account: nothing is carried across a hole (a position open when a hole starts has an
//!   unknown fate and is reported as such). With too little readable data the verdict is
//!   « données insuffisantes ». Nothing is filled in.

use crate::entry::{decide, Facts, V1Position, Verdict};
use crate::settings::V1Settings;
use crate::signal::{Outcome, SignalEngine};
use aegis_types::Side;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const DAY_MS: i64 = 86_400_000;

/// One archived tick (UTC ms, Bid, Ask).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BtTick {
    pub ts: i64,
    pub bid: f64,
    pub ask: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BacktestParams {
    /// Instrument sheet (from MT5).
    pub point: f64,
    pub tick_size: f64,
    /// Value of one `tick_size` move for 1 lot, account currency.
    pub tick_value: f64,
    /// Round-turn commission per lot, account currency (0 if the account has none).
    pub commission_per_lot: f64,
    /// Swap per lot per night, account currency (negative = cost).
    pub swap_long: f64,
    pub swap_short: f64,
    /// Hour (UTC) of the broker's daily rollover, when swap is charged.
    pub rollover_utc_hour: u32,
    pub initial_balance: f64,
    /// Accounting day used by the daily loss limit (same offset as the engine; 0 = UTC midnight).
    pub day_offset_ms: i64,
    /// Periods missing from the archive (data gaps).
    pub gaps: Vec<(i64, i64)>,
}

impl Default for BacktestParams {
    fn default() -> Self {
        BacktestParams {
            point: 0.00001,
            tick_size: 0.00001,
            tick_value: 1.0,
            commission_per_lot: 0.0,
            swap_long: 0.0,
            swap_short: 0.0,
            rollover_utc_hour: 22,
            initial_balance: 1_000.0,
            day_offset_ms: 0,
            gaps: Vec::new(),
        }
    }
}

impl BacktestParams {
    pub fn validate(&self) -> Result<(), String> {
        let pos = |v: f64| v.is_finite() && v > 0.0;
        if !pos(self.point) || !pos(self.tick_size) || !pos(self.tick_value) {
            return Err("fiche de l'instrument invalide (point, taille et valeur du tick)".into());
        }
        if !(self.commission_per_lot.is_finite() && (0.0..=1_000.0).contains(&self.commission_per_lot)) {
            return Err("commission par lot : 0 à 1 000".into());
        }
        if !self.swap_long.is_finite() || !self.swap_short.is_finite() {
            return Err("swap invalide".into());
        }
        if self.rollover_utc_hour > 23 {
            return Err("heure du changement de jour : 0 à 23".into());
        }
        if !pos(self.initial_balance) {
            return Err("capital de départ : montant positif".into());
        }
        Ok(())
    }

    fn money(&self, side: Side, entry: f64, price: f64, volume: f64) -> f64 {
        (price - entry) * side.sign() / self.tick_size * self.tick_value * volume
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataStatus {
    Complete,
    /// Holes in the archive: results computed on the data present, holes listed.
    Incomplete,
    /// Not enough readable data for a result worth reading.
    Insufficient,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BtTrade {
    /// Continuous data segment the trade belongs to.
    pub segment: usize,
    pub cid: String,
    pub side: Side,
    pub volume: f64,
    pub entry_ts: i64,
    pub entry: f64,
    pub tp: f64,
    pub exit_ts: Option<i64>,
    pub exit: Option<f64>,
    pub commission: f64,
    pub swap: f64,
    /// Price result: at the take-profit when closed, at the last price when still open.
    pub profit: f64,
    /// Worst floating result of the position during its life (account currency).
    pub worst_floating: f64,
}

impl BtTrade {
    pub fn net(&self) -> f64 {
        self.profit + self.swap - self.commission
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BtDay {
    /// Start of the accounting day (UTC ms).
    pub day_start_ts: i64,
    pub entries: u32,
    pub take_profits: u32,
    /// Balance change of the day (TP results − commissions + swaps).
    pub realised: f64,
    pub equity_end: f64,
    pub open_end: u32,
}

/// One continuous stretch of archived data (no hole), simulated on a fresh account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BtSegment {
    pub from_ts: i64,
    pub to_ts: i64,
    pub ticks: u64,
    pub readable_minutes: u64,
    pub entries: u64,
    pub take_profits: u64,
    pub still_open: u64,
    /// A hole of the archive follows: the fate of the positions still open is unknown.
    pub ends_at_hole: bool,
    pub realised_net: f64,
    pub open_net: f64,
    pub max_drawdown: f64,
    pub max_floating_loss: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BtCounts {
    pub evaluations: u64,
    /// Evaluations where both candles had a known opening.
    pub readable: u64,
    pub buy_signals: u64,
    pub sell_signals: u64,
    pub no_signal: u64,
    pub unknown_opening: u64,
    pub missed_windows: u64,
    pub entries: u64,
    pub waits: u64,
    pub blocked: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacktestReport {
    pub symbol: String,
    pub settings: V1Settings,
    pub params: BacktestParams,
    pub first_tick_ts: Option<i64>,
    pub last_tick_ts: Option<i64>,
    pub ticks: u64,
    pub invalid_ticks: u64,
    pub status: DataStatus,
    pub data_notes: Vec<String>,
    pub counts: BtCounts,
    /// Why entries were blocked, by kind.
    pub blocked_by: BTreeMap<String, u64>,
    pub take_profits: u64,
    pub still_open: u64,
    /// Sum of the closed positions' results (TP − their commission and swap).
    pub realised_net: f64,
    /// Open positions at the last price, with their commission and swap.
    pub open_net: f64,
    pub commissions: f64,
    pub swaps: f64,
    /// Equity change summed over the segments (realised + open positions at their last price).
    pub net_change: f64,
    /// Lowest floating result of all open positions together (account currency, ≤ 0).
    pub max_floating_loss: f64,
    /// Largest fall of the equity from a previous peak (account currency, ≥ 0).
    pub max_drawdown: f64,
    pub max_drawdown_pct: f64,
    pub max_open_positions: u32,
    pub avg_time_to_tp_ms: Option<i64>,
    pub max_time_to_tp_ms: Option<i64>,
    pub longest_open_ms: Option<i64>,
    pub segments: Vec<BtSegment>,
    pub days: Vec<BtDay>,
    pub trades: Vec<BtTrade>,
    pub summary: String,
}

fn block_kind(r: &str) -> &'static str {
    let k = [
        ("arrêt d'urgence", "arrêt d'urgence"),
        ("déconnecté", "terminal déconnecté"),
        ("trading non autorisé", "trading non autorisé"),
        ("données périmées", "données périmées"),
        ("spread", "spread"),
        ("perte du jour", "perte du jour atteinte"),
        ("résultat du jour", "résultat du jour inconnu"),
        ("déjà ouverte", "maximum de positions"),
        ("volume total", "volume total"),
    ];
    k.iter().find(|(needle, _)| r.contains(needle)).map(|(_, kind)| *kind).unwrap_or("autre")
}

/// Is the rollover at `ts` one that charges swap, and how many nights?
fn swap_nights(ts: i64) -> i64 {
    // Day that ends at this rollover (12 h before it): Monday = 0.
    let weekday = ((ts - 12 * 3_600_000).div_euclid(DAY_MS) + 3).rem_euclid(7);
    match weekday {
        2 => 3,     // Wednesday: triple (weekend)
        5 | 6 => 0, // Saturday, Sunday: market closed
        _ => 1,
    }
}

fn shifted_day(ts: i64, offset: i64) -> i64 {
    (ts + offset).div_euclid(DAY_MS)
}

struct SegOut {
    counts: BtCounts,
    blocked_by: BTreeMap<String, u64>,
    trades: Vec<BtTrade>,
    open: Vec<usize>,
    days: Vec<BtDay>,
    balance: f64,
    last: Option<BtTick>,
    max_dd: f64,
    max_floating_loss: f64,
    max_open: u32,
}

/// One continuous segment of data, on a fresh account.
fn simulate(segment: usize, s: &V1Settings, p: &BacktestParams, ticks: &[BtTick]) -> SegOut {
    let mut sig = SignalEngine::new(s.window_ms(), s.max_tick_gap_s as i64 * 1_000, None);
    let mut o = SegOut {
        counts: BtCounts::default(),
        blocked_by: BTreeMap::new(),
        trades: Vec::new(),
        open: Vec::new(),
        days: Vec::new(),
        balance: p.initial_balance,
        last: None,
        max_dd: 0.0,
        max_floating_loss: 0.0,
        max_open: 0,
    };
    let mut last_entry: Option<i64> = None;
    let mut peak = p.initial_balance;
    let (mut day, mut day_start_equity, mut day_start_balance) = (i64::MIN, p.initial_balance, p.initial_balance);
    let h = p.rollover_utc_hour as i64 * 3_600_000;
    let mut next_rollover = ticks.first().map(|t| (t.ts - h).div_euclid(DAY_MS) * DAY_MS + h + DAY_MS).unwrap_or(i64::MAX);

    for t in ticks {
        // Swap at each rollover passed.
        while t.ts >= next_rollover {
            let nights = swap_nights(next_rollover) as f64;
            for &i in &o.open {
                let tr = &mut o.trades[i];
                let sw = if tr.side == Side::Buy { p.swap_long } else { p.swap_short } * tr.volume * nights;
                tr.swap += sw;
                o.balance += sw;
            }
            next_rollover += DAY_MS;
        }
        // Take-profits.
        let mut still = Vec::with_capacity(o.open.len());
        for &i in &o.open {
            let tr = &mut o.trades[i];
            let hit = match tr.side {
                Side::Buy => t.bid >= tr.tp,
                Side::Sell => t.ask <= tr.tp,
            };
            if hit {
                tr.exit_ts = Some(t.ts);
                tr.exit = Some(tr.tp);
                tr.profit = p.money(tr.side, tr.entry, tr.tp, tr.volume);
                o.balance += tr.profit;
                if let Some(d) = o.days.last_mut() {
                    d.take_profits += 1;
                }
            } else {
                still.push(i);
            }
        }
        o.open = still;
        // Floating result, equity, drawdown.
        let mut floating = 0.0;
        for &i in &o.open {
            let tr = &mut o.trades[i];
            let price = if tr.side == Side::Buy { t.bid } else { t.ask };
            let f = p.money(tr.side, tr.entry, price, tr.volume);
            tr.worst_floating = tr.worst_floating.min(f);
            floating += f;
        }
        let equity = o.balance + floating;
        o.max_floating_loss = o.max_floating_loss.min(floating);
        peak = peak.max(equity);
        o.max_dd = o.max_dd.max(peak - equity);
        // Accounting day (daily loss limit).
        let d = shifted_day(t.ts, p.day_offset_ms);
        if d != day {
            if let Some(prev) = o.days.last_mut() {
                prev.realised = o.balance - day_start_balance;
            }
            day = d;
            day_start_equity = equity;
            day_start_balance = o.balance;
            o.days.push(BtDay { day_start_ts: d * DAY_MS - p.day_offset_ms, ..Default::default() });
        }
        // V1 decisions: exactly the live code.
        for ev in sig.on_tick(t.ts, t.bid) {
            let c = &mut o.counts;
            c.evaluations += 1;
            let readable = ev.m1.as_ref().is_some_and(|c| c.color.is_some()) && ev.m2.as_ref().is_some_and(|c| c.color.is_some());
            c.readable += readable as u64;
            match (ev.outcome, ev.signal) {
                (Outcome::Signal, Some(Side::Buy)) => c.buy_signals += 1,
                (Outcome::Signal, Some(Side::Sell)) => c.sell_signals += 1,
                (Outcome::Missed, _) => c.missed_windows += 1,
                _ if !readable => c.unknown_opening += 1,
                _ => c.no_signal += 1,
            }
            let facts = Facts {
                connected: true,
                trade_allowed: true,
                emergency_stop: None,
                positions: o.open.iter().map(|&i| V1Position { ticket: i as i64, side: o.trades[i].side, volume: o.trades[i].volume, open_ts: o.trades[i].entry_ts }).collect(),
                in_flight: 0,
                in_flight_volume: 0.0,
                spread_points: Some((t.ask - t.bid) / p.point),
                data_age_ms: 0,
                day_net: Some(equity - day_start_equity),
                last_entry_ts: last_entry,
            };
            let dec = decide(s, &ev, &facts);
            match dec.verdict {
                Verdict::Enter => {
                    let side = dec.side.unwrap_or(Side::Buy);
                    let entry = if side == Side::Buy { t.ask } else { t.bid };
                    let commission = p.commission_per_lot * dec.volume;
                    o.balance -= commission;
                    o.trades.push(BtTrade {
                        segment,
                        cid: dec.cid.clone().unwrap_or_default(),
                        side,
                        volume: dec.volume,
                        entry_ts: t.ts,
                        entry,
                        tp: entry + side.sign() * dec.tp_points * p.point,
                        exit_ts: None,
                        exit: None,
                        commission,
                        swap: 0.0,
                        profit: 0.0,
                        worst_floating: 0.0,
                    });
                    o.open.push(o.trades.len() - 1);
                    last_entry = Some(t.ts);
                    o.counts.entries += 1;
                    if let Some(d) = o.days.last_mut() {
                        d.entries += 1;
                    }
                    o.max_open = o.max_open.max(o.open.len() as u32);
                }
                Verdict::Wait => o.counts.waits += 1,
                Verdict::Blocked => {
                    o.counts.blocked += 1;
                    for r in dec.reasons.iter().skip(1) {
                        *o.blocked_by.entry(block_kind(r).to_string()).or_default() += 1;
                    }
                }
                Verdict::NoSignal => {}
            }
        }
        if let Some(d) = o.days.last_mut() {
            d.equity_end = equity;
            d.open_end = o.open.len() as u32;
        }
        o.last = Some(*t);
    }
    if let Some(d) = o.days.last_mut() {
        d.realised = o.balance - day_start_balance;
    }
    // Positions still open: valued at the last price of the segment, never closed.
    if let Some(l) = o.last {
        for &i in &o.open {
            let tr = &mut o.trades[i];
            let price = if tr.side == Side::Buy { l.bid } else { l.ask };
            tr.profit = p.money(tr.side, tr.entry, price, tr.volume);
        }
    }
    o
}

fn add_counts(a: &mut BtCounts, b: &BtCounts) {
    a.evaluations += b.evaluations;
    a.readable += b.readable;
    a.buy_signals += b.buy_signals;
    a.sell_signals += b.sell_signals;
    a.no_signal += b.no_signal;
    a.unknown_opening += b.unknown_opening;
    a.missed_windows += b.missed_windows;
    a.entries += b.entries;
    a.waits += b.waits;
    a.blocked += b.blocked;
}

pub fn run(symbol: &str, s: &V1Settings, p: &BacktestParams, ticks: &[BtTick]) -> Result<BacktestReport, String> {
    let s = V1Settings { mode: crate::settings::V1Mode::Backtest, ..s.clone() };
    s.validate()?;
    p.validate()?;
    // Valid ticks, in time order.
    let mut valid: Vec<BtTick> = Vec::with_capacity(ticks.len());
    let mut invalid = 0u64;
    for t in ticks {
        if !(t.bid.is_finite() && t.ask.is_finite() && t.bid > 0.0 && t.ask >= t.bid) || valid.last().is_some_and(|l| t.ts < l.ts) {
            invalid += 1;
        } else {
            valid.push(*t);
        }
    }
    // Continuous segments: split at every hole of the archive. Nothing is carried across a
    // hole (what happened there is unknown).
    let mut gaps = p.gaps.clone();
    gaps.sort();
    let mut bounds = vec![0usize];
    for i in 1..valid.len() {
        let (a, b) = (valid[i - 1].ts, valid[i].ts);
        if gaps.iter().any(|(x, y)| *x < b && *y > a) {
            bounds.push(i);
        }
    }
    bounds.push(valid.len());

    let mut counts = BtCounts::default();
    let mut blocked_by: BTreeMap<String, u64> = BTreeMap::new();
    let (mut trades, mut days, mut segments) = (Vec::new(), Vec::new(), Vec::new());
    let (mut still_open, mut net_change, mut max_dd, mut max_floating_loss, mut max_open) = (0u64, 0.0f64, 0.0f64, 0.0f64, 0u32);
    let mut longest_open: Option<i64> = None;
    for (k, w) in bounds.windows(2).enumerate() {
        let seg = &valid[w[0]..w[1]];
        if seg.is_empty() {
            continue;
        }
        let o = simulate(segments.len(), &s, p, seg);
        let last_ts = o.last.map(|l| l.ts).unwrap_or(seg[0].ts);
        let open_net: f64 = o.open.iter().map(|&i| o.trades[i].net()).sum();
        let realised: f64 = o.trades.iter().filter(|t| t.exit_ts.is_some()).map(|t| t.net()).sum();
        if let Some(lo) = o.open.iter().map(|&i| last_ts - o.trades[i].entry_ts).max() {
            longest_open = Some(longest_open.unwrap_or(0).max(lo));
        }
        segments.push(BtSegment {
            from_ts: seg[0].ts,
            to_ts: last_ts,
            ticks: seg.len() as u64,
            readable_minutes: o.counts.readable,
            entries: o.counts.entries,
            take_profits: o.trades.iter().filter(|t| t.exit_ts.is_some()).count() as u64,
            still_open: o.open.len() as u64,
            ends_at_hole: k + 2 < bounds.len(),
            realised_net: realised,
            open_net,
            max_drawdown: o.max_dd,
            max_floating_loss: o.max_floating_loss,
        });
        add_counts(&mut counts, &o.counts);
        for (k2, v) in o.blocked_by {
            *blocked_by.entry(k2).or_default() += v;
        }
        still_open += o.open.len() as u64;
        net_change += o.balance - p.initial_balance + o.open.iter().map(|&i| o.trades[i].profit).sum::<f64>();
        max_dd = max_dd.max(o.max_dd);
        max_floating_loss = max_floating_loss.min(o.max_floating_loss);
        max_open = max_open.max(o.max_open);
        trades.extend(o.trades);
        days.extend(o.days);
    }

    let closed: Vec<&BtTrade> = trades.iter().filter(|t| t.exit_ts.is_some()).collect();
    let tp_times: Vec<i64> = closed.iter().map(|t| t.exit_ts.unwrap_or(t.entry_ts) - t.entry_ts).collect();
    let realised_net: f64 = closed.iter().map(|t| t.net()).sum();
    let open_net: f64 = trades.iter().filter(|t| t.exit_ts.is_none()).map(|t| t.net()).sum();
    let unknown_fate: u64 = segments.iter().filter(|g| g.ends_at_hole).map(|g| g.still_open).sum();

    // Data quality.
    let mut notes = Vec::new();
    let span_ms: i64 = segments.iter().map(|g| g.to_ts - g.from_ts).sum();
    let status = if valid.is_empty() {
        notes.push("aucun tick archivé sur la période".to_string());
        DataStatus::Insufficient
    } else if counts.readable < 60 {
        notes.push(format!("{} minute(s) lisible(s) seulement (au moins 60 nécessaires, soit une heure de données continues)", counts.readable));
        DataStatus::Insufficient
    } else if segments.len() > 1 {
        let missing: i64 = p.gaps.iter().map(|(a, b)| b - a).sum();
        notes.push(format!(
            "{} trou(s) dans l'archive ({} min au total) : {} segment(s) continu(s), chacun simulé à part sur un compte neuf ; rien n'est complété ni porté à travers un trou",
            segments.len() - 1,
            missing / 60_000,
            segments.len()
        ));
        if unknown_fate > 0 {
            notes.push(format!("{unknown_fate} position(s) ouverte(s) au début d'un trou : sort inconnu (valorisées au dernier prix avant le trou, comptées parmi les positions ouvertes)"));
        }
        DataStatus::Incomplete
    } else {
        DataStatus::Complete
    };
    if invalid > 0 {
        notes.push(format!("{invalid} tick(s) invalide(s) ou hors d'ordre écarté(s)"));
    }
    if counts.missed_windows > 0 || counts.unknown_opening > 0 {
        notes.push(format!("{} fenêtre(s) manquée(s), {} minute(s) à ouverture inconnue (début de segment, marché calme)", counts.missed_windows, counts.unknown_opening));
    }
    notes.push(format!(
        "entrée au prix du tick déclencheur (Ask/Bid, spread réel), latence d'exécution non simulée ; swap compté à {:02}:00 UTC (triple le mercredi), heure du broker supposée",
        p.rollover_utc_hour
    ));

    let summary = if status == DataStatus::Insufficient {
        format!("données insuffisantes : {}", notes[0])
    } else {
        format!(
            "{} h de données en {} segment(s), {} entrée(s), {} take-profit atteint(s), {} position(s) encore ouverte(s) ; réalisé {:+.2}, positions ouvertes {:+.2}, pire perte latente {:.2}, baisse maximale {:.2} ({:.1} %) — résultat sur données passées, ne prédit pas l'avenir",
            (span_ms as f64 / 3_600_000.0 * 10.0).round() / 10.0,
            segments.len(),
            counts.entries,
            closed.len(),
            still_open,
            realised_net,
            open_net,
            max_floating_loss,
            max_dd,
            max_dd / p.initial_balance * 100.0
        )
    };
    Ok(BacktestReport {
        symbol: symbol.to_string(),
        settings: s,
        params: p.clone(),
        first_tick_ts: valid.first().map(|t| t.ts),
        last_tick_ts: valid.last().map(|t| t.ts),
        ticks: valid.len() as u64,
        invalid_ticks: invalid,
        status,
        data_notes: notes,
        counts,
        blocked_by,
        take_profits: closed.len() as u64,
        still_open,
        realised_net,
        open_net,
        commissions: trades.iter().map(|t| t.commission).sum(),
        swaps: trades.iter().map(|t| t.swap).sum(),
        net_change,
        max_floating_loss,
        max_drawdown: max_dd,
        max_drawdown_pct: max_dd / p.initial_balance * 100.0,
        max_open_positions: max_open,
        avg_time_to_tp_ms: if tp_times.is_empty() { None } else { Some(tp_times.iter().sum::<i64>() / tp_times.len() as i64) },
        max_time_to_tp_ms: tp_times.iter().copied().max(),
        longest_open_ms: longest_open,
        segments,
        days,
        trades,
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monday 2025-12-08 00:00 UTC (an even minute).
    const T0: i64 = 1_765_152_000_000;
    const S: i64 = 1_000;
    const MIN: i64 = 60_000;

    fn settings() -> V1Settings {
        V1Settings { symbol: "EURUSD".into(), tp_points: 100.0, max_total_volume: 1.0, max_daily_loss: 1_000.0, ..Default::default() }
    }

    /// One tick every 2 s from `from` to `to` (minutes), price given by `f(seconds since T0)`,
    /// spread 1 pip (10 points).
    fn ticks(from_min: i64, to_min: i64, f: impl Fn(i64) -> f64) -> Vec<BtTick> {
        (from_min * 30..to_min * 30)
            .map(|i| {
                let ts = T0 + i * 2 * S;
                let bid = (f((ts - T0) / S) * 100_000.0).round() / 100_000.0;
                BtTick { ts, bid, ask: bid + 0.0001 }
            })
            .collect()
    }

    #[test]
    fn weekdays_and_swap_nights() {
        assert_eq!(swap_nights(T0 + 22 * 3_600_000), 1, "lundi");
        assert_eq!(swap_nights(T0 + 2 * DAY_MS + 22 * 3_600_000), 3, "mercredi");
        assert_eq!(swap_nights(T0 + 4 * DAY_MS + 22 * 3_600_000), 1, "vendredi");
        assert_eq!(swap_nights(T0 + 5 * DAY_MS + 22 * 3_600_000), 0, "samedi");
        assert_eq!(swap_nights(T0 + 6 * DAY_MS + 22 * 3_600_000), 0, "dimanche");
    }

    #[test]
    fn rising_market_every_entry_reaches_its_take_profit() {
        // +3 points per second: a BUY at Ask reaches Ask + 100 points (Bid) after ~37 s, before
        // the next minute: one entry per minute.
        let t = ticks(0, 180, |sec| 1.1000 + sec as f64 * 0.00003);
        let r = run("EURUSD", &settings(), &BacktestParams::default(), &t).unwrap();
        assert_eq!(r.status, DataStatus::Complete, "{:?}", r.data_notes);
        assert!(r.counts.entries >= 170, "{:?}", r.counts);
        assert_eq!(r.counts.waits, 0);
        assert_eq!(r.counts.sell_signals, 0);
        // Every position is closed by its TP within the data, except the last ones.
        assert!(r.still_open <= 1, "{}", r.still_open);
        assert_eq!(r.take_profits + r.still_open, r.counts.entries);
        // Each TP pays 100 points − 0 commission = 1.00 USD for 0.01 lot (tick value 1 USD/lot).
        for tr in r.trades.iter().filter(|t| t.exit.is_some()) {
            assert_eq!(tr.side, Side::Buy);
            assert!((tr.profit - 1.0).abs() < 1e-6, "{tr:?}");
            assert!((tr.tp - tr.entry - 0.001).abs() < 1e-9);
        }
        assert!((r.realised_net - r.take_profits as f64).abs() < 1e-6);
        assert!(r.max_open_positions <= 5);
        assert!(r.summary.contains("ne prédit pas l'avenir"));
    }

    #[test]
    fn falling_market_without_tp_holds_five_positions_and_blocks_the_rest() {
        // A BUY first (rising 3 min), then a steady fall: the BUY never reaches its TP; SELLs
        // every 10 min ... until 5 positions; nothing ever closes them.
        let t = ticks(0, 120, |sec| if sec < 150 { 1.1000 + sec as f64 * 0.000001 } else { 1.10015 - (sec - 150) as f64 * 0.0000002 });
        let p = BacktestParams { swap_long: -0.7, swap_short: -1.0, ..Default::default() };
        let s = V1Settings { tp_points: 100_000.0, ..settings() };
        let r = run("EURUSD", &s, &p, &t).unwrap();
        assert_eq!(r.counts.entries, 5, "{:?} {:?}", r.counts, r.blocked_by);
        assert_eq!(r.still_open, 5);
        assert_eq!(r.take_profits, 0);
        assert!(r.blocked_by.get("maximum de positions").copied().unwrap_or(0) > 0, "{:?}", r.blocked_by);
        // Entries 10 minutes apart (minute of the evaluation).
        let mins: Vec<i64> = r.trades.iter().map(|t| (t.entry_ts - T0) / MIN).collect();
        assert!(mins.windows(2).all(|w| w[1] - w[0] >= 10), "{mins:?}");
        // Open positions are valued, not closed; the floating loss and the drawdown are shown.
        assert!(r.trades.iter().all(|t| t.exit.is_none()));
        assert!(r.max_floating_loss < 0.0);
        assert!(r.max_drawdown > 0.0);
        assert!((r.net_change - (r.trades.iter().map(|t| t.profit + t.swap - t.commission).sum::<f64>())).abs() < 1e-9);
        assert_eq!(r.segments.len(), 1);
        assert!(r.longest_open_ms.unwrap() > 60 * MIN);
    }

    #[test]
    fn commission_spread_swap_and_daily_loss_are_applied() {
        // Rising market crossing Monday's 22:00 UTC rollover with positions open.
        let t = ticks(21 * 60, 23 * 60, |sec| 1.1000 + (sec - 21 * 3600) as f64 * 0.000001);
        let p = BacktestParams { commission_per_lot: 7.0, swap_long: -0.7, ..Default::default() };
        let r = run("EURUSD", &V1Settings { tp_points: 300.0, ..settings() }, &p, &t).unwrap();
        assert!(r.counts.entries > 0);
        assert!((r.commissions - 0.07 * r.counts.entries as f64).abs() < 1e-9);
        assert!(r.swaps < 0.0, "swap compté au changement de jour : {}", r.swaps);
        // Spread too wide → blocked with its reason.
        let wide: Vec<BtTick> = ticks(0, 30, |sec| 1.1 + sec as f64 * 0.00001).into_iter().map(|t| BtTick { ask: t.bid + 0.0005, ..t }).collect();
        let r = run("EURUSD", &settings(), &BacktestParams::default(), &wide).unwrap();
        assert_eq!(r.counts.entries, 0);
        assert!(r.blocked_by.get("spread").copied().unwrap_or(0) > 0, "{:?}", r.blocked_by);
        // Daily loss: the BUY of minute 0 loses ≈ 0.85 at minute 10 (limit 0.50): the SELL that
        // would follow is blocked.
        let t = ticks(0, 120, |sec| if sec < 150 { 1.1000 + sec as f64 * 0.000001 } else { 1.10015 - (sec - 150) as f64 * 0.000002 });
        let r = run("EURUSD", &V1Settings { max_daily_loss: 0.5, tp_points: 100_000.0, ..settings() }, &BacktestParams::default(), &t).unwrap();
        assert!(r.blocked_by.get("perte du jour atteinte").copied().unwrap_or(0) > 0, "{:?}", r.blocked_by);
    }

    #[test]
    fn holes_and_too_little_data_are_reported_never_filled() {
        let r = run("EURUSD", &settings(), &BacktestParams::default(), &[]).unwrap();
        assert_eq!(r.status, DataStatus::Insufficient);
        assert!(r.summary.starts_with("données insuffisantes"));
        let r = run("EURUSD", &settings(), &BacktestParams::default(), &ticks(0, 20, |s| 1.1 + s as f64 * 1e-6)).unwrap();
        assert_eq!(r.status, DataStatus::Insufficient, "20 minutes seulement");
        // A 15 s hole in the archive across the opening of minute 61 (shorter than the 60 s
        // gap rule, first tick of minute 61 before the end of its window): marked as a gap, the minute gives no signal, the report says so.
        let mut t = ticks(0, 180, |s| 1.1 + s as f64 * 3e-5);
        let hole = (T0 + 61 * MIN - 10 * S, T0 + 61 * MIN + 5 * S);
        t.retain(|x| x.ts < hole.0 || x.ts > hole.1);
        let p = BacktestParams { gaps: vec![hole], ..Default::default() };
        let r = run("EURUSD", &settings(), &p, &t).unwrap();
        assert_eq!(r.status, DataStatus::Incomplete);
        assert!(r.trades.iter().all(|x| (x.entry_ts - T0) / MIN != 61), "aucune entrée sur la minute du trou");
        assert!(r.data_notes.iter().any(|n| n.contains("trou")));
        let without = run("EURUSD", &settings(), &BacktestParams::default(), &t).unwrap();
        assert!(without.trades.iter().any(|x| (x.entry_ts - T0) / MIN == 61), "sans la liste des trous, la minute 61 serait lue");
        assert_eq!(r.segments.len(), 2);
        assert!(r.segments[0].ends_at_hole && !r.segments[1].ends_at_hole);
    }

    #[test]
    fn nothing_is_carried_across_a_hole() {
        // Minutes 0–90: a BUY whose TP (huge) is never reached; a 3-day hole; then a strong rise
        // that WOULD reach that TP. The position must stay open with an unknown fate.
        let mut t = ticks(0, 90, |s| 1.1 + s as f64 * 1e-6);
        let after: Vec<BtTick> = ticks(0, 90, |s| 1.2 + s as f64 * 1e-6).into_iter().map(|x| BtTick { ts: x.ts + 3 * DAY_MS, ..x }).collect();
        t.extend(after);
        let hole = (T0 + 90 * MIN, T0 + 3 * DAY_MS);
        let s = V1Settings { tp_points: 2_000.0, ..settings() };
        let r = run("EURUSD", &s, &BacktestParams { gaps: vec![hole], ..Default::default() }, &t).unwrap();
        assert_eq!(r.segments.len(), 2);
        let first: Vec<&BtTrade> = r.trades.iter().filter(|x| x.segment == 0).collect();
        assert!(!first.is_empty());
        assert!(first.iter().all(|x| x.exit_ts.is_none()), "fermée à travers le trou : {first:?}");
        assert!(r.data_notes.iter().any(|n| n.contains("sort inconnu")), "{:?}", r.data_notes);
        // Each segment starts on a fresh account: the 5 positions of segment 0 do not block
        // segment 1.
        assert!(r.trades.iter().any(|x| x.segment == 1));
    }

    #[test]
    fn same_inputs_same_report_and_invalid_inputs_refused() {
        let t = ticks(0, 90, |s| 1.1 + ((s / 37) % 5) as f64 * 1e-5);
        let a = run("EURUSD", &settings(), &BacktestParams::default(), &t).unwrap();
        let b = run("EURUSD", &settings(), &BacktestParams::default(), &t).unwrap();
        assert_eq!(a, b);
        assert!(run("EURUSD", &V1Settings { window_s: 7, ..settings() }, &BacktestParams::default(), &t).is_err());
        assert!(run("EURUSD", &settings(), &BacktestParams { tick_value: 0.0, ..Default::default() }, &t).is_err());
        let mut bad = t.clone();
        bad.insert(10, BtTick { ts: T0, bid: f64::NAN, ask: 1.0 });
        let r = run("EURUSD", &settings(), &BacktestParams::default(), &bad).unwrap();
        assert_eq!(r.invalid_ticks, 1);
    }
}
