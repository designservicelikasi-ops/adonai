//! Entry decision of V1, from one evaluation of the window and the FACTS of the account.
//!
//! - No V1 position open: entry on the signal.
//! - V1 positions open (none has reached its take-profit yet): a new entry only once
//!   `reentry` has passed since the last entry (counted in M1 minutes: minute of the last entry
//!   to the minute evaluated) AND M1/M2 agree again (a BUY or SELL signal).
//!   "Toujours dans le même sens" is read literally: M1 and M2 agree with each other; the new
//!   entry takes the side of the current signal (see DECISIONS.md). Repeatable. A position is
//!   never closed here.
//! - At most `max_positions` V1 positions, counted on the ACCOUNT (broker snapshot) plus the
//!   orders sent and not confirmed yet — never from memory alone.
//! - Global protections, each with its reason: emergency stop, terminal disconnected, trading
//!   not allowed by the account, data too old, spread too wide, daily loss reached (or day result
//!   unknown), total volume. They limit the damage; they do not guarantee anything.
//! - Anti-duplicate key: the order id is derived from the minute evaluated (`v1-<symbol>-<minute>`):
//!   the same minute can never give two orders, even after a restart.

use crate::settings::V1Settings;
use crate::signal::{hms, slot_of, Evaluation, M1_MS};
use aegis_types::Side;
use serde::{Deserialize, Serialize};

pub const CID_PREFIX: &str = "v1-";

/// Order id (also the MT5 comment) of the entry decided for the M1 minute opened at `m1_open_ts`.
pub fn cid_for(symbol: &str, m1_open_ts: i64) -> String {
    format!("{CID_PREFIX}{symbol}-{}", m1_open_ts.div_euclid(60_000))
}

/// Is this MT5 comment / order id one of V1's?
pub fn is_v1(comment: &str) -> bool {
    comment.starts_with(CID_PREFIX)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct V1Position {
    pub ticket: i64,
    pub side: Side,
    pub volume: f64,
    /// Opening time (broker time).
    pub open_ts: i64,
}

/// What is true at the time of the decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Facts {
    pub connected: bool,
    pub trade_allowed: bool,
    /// Reason of the emergency stop when it is engaged.
    pub emergency_stop: Option<String>,
    /// V1 positions open on the account (broker snapshot).
    pub positions: Vec<V1Position>,
    /// V1 orders sent and not yet confirmed (count, volume).
    pub in_flight: u32,
    pub in_flight_volume: f64,
    /// Spread of the last tick, in points (`None` = unknown).
    pub spread_points: Option<f64>,
    /// Age of the triggering tick at the decision: engine clock (UTC) − tick time (UTC, the
    /// connector converts the broker time). Catches ticks replayed by the terminal after a
    /// reconnection and late deliveries. Measured in real conditions on 2026-12-08: ≈ 70 ms.
    pub data_age_ms: i64,
    /// Day result, realised + floating, account currency (`None` = unknown).
    pub day_net: Option<f64>,
    /// Time of the last V1 entry (broker time), from the saved state.
    pub last_entry_ts: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Enter now.
    Enter,
    /// No signal (opposite or neutral candles, unknown opening, window missed).
    NoSignal,
    /// Signal, but positions are open and the re-entry delay has not passed.
    Wait,
    /// Signal, but a limit or a protection forbids the entry.
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub m1_open_ts: i64,
    /// Broker time of the decision.
    pub at_ts: i64,
    pub verdict: Verdict,
    pub side: Option<Side>,
    pub volume: f64,
    pub tp_points: f64,
    /// Order id when `Enter`.
    pub cid: Option<String>,
    pub reasons: Vec<String>,
    /// V1 positions counted (account + in flight).
    pub positions: u32,
    /// Earliest time of the next entry while positions are open.
    pub next_entry_ts: Option<i64>,
}

pub fn decide(s: &V1Settings, ev: &Evaluation, f: &Facts) -> Decision {
    let count = f.positions.len() as u32 + f.in_flight;
    // The delay is counted in M1 minutes: from the minute of the last entry to the minute
    // evaluated (an entry decided at 06:00:10 and filled at 06:00:10.3 allows the next one at
    // the window of 06:10, not 06:11).
    let last_entry = f.positions.iter().map(|p| p.open_ts).chain(f.last_entry_ts).max();
    let next_entry_ts = if count > 0 { last_entry.map(|l| slot_of(l, M1_MS) + s.reentry_ms()) } else { None };
    let mut d = Decision {
        m1_open_ts: ev.m1_open_ts,
        at_ts: ev.decided_ts,
        verdict: Verdict::NoSignal,
        side: ev.signal,
        volume: s.volume,
        tp_points: s.tp_points,
        cid: None,
        reasons: Vec::new(),
        positions: count,
        next_entry_ts,
    };
    let Some(side) = ev.signal else {
        d.reasons.push(ev.reason.clone());
        return d;
    };
    // Strategy rule: positions still open -> wait for the re-entry delay.
    if let Some(next) = next_entry_ts.filter(|n| ev.m1_open_ts < *n) {
        d.verdict = Verdict::Wait;
        d.reasons.push(format!(
            "{} : {count} position(s) V1 ouverte(s) ; nouvelle entrée possible à la fenêtre de {} ({} min après la minute de la dernière entrée)",
            ev.reason,
            hms(next),
            s.reentry_min
        ));
        return d;
    }
    let mut b = Vec::new();
    if let Some(why) = &f.emergency_stop {
        b.push(format!("arrêt d'urgence engagé : {why}"));
    }
    if !f.connected {
        b.push("terminal MT5 déconnecté".to_string());
    }
    if !f.trade_allowed {
        b.push("trading non autorisé par le terminal ou le compte".to_string());
    }
    if ev.delay_ms() > s.stale_ms {
        b.push(format!("données périmées : décision {} ms après la fin de la fenêtre (maximum {} ms)", ev.delay_ms(), s.stale_ms));
    }
    if f.data_age_ms > s.stale_ms {
        b.push(format!("données périmées : tick traité {} ms après son heure (rejeu après reconnexion ou retard ; maximum {} ms)", f.data_age_ms, s.stale_ms));
    }
    match f.spread_points {
        None => b.push("spread inconnu".to_string()),
        Some(sp) if !sp.is_finite() || sp > s.max_spread_points => b.push(format!("spread trop élevé : {sp:.1} points (maximum {:.1})", s.max_spread_points)),
        _ => {}
    }
    match f.day_net {
        None => b.push("résultat du jour inconnu (compte pas encore lu)".to_string()),
        Some(n) if !n.is_finite() || n <= -s.max_daily_loss => b.push(format!("perte du jour atteinte : {n:.2} (limite −{:.2})", s.max_daily_loss)),
        _ => {}
    }
    if count >= s.max_positions {
        b.push(format!("{count} position(s) V1 déjà ouverte(s) ou en cours d'envoi (maximum {})", s.max_positions));
    }
    let volume_open: f64 = f.positions.iter().map(|p| p.volume).sum::<f64>() + f.in_flight_volume;
    if volume_open + s.volume > s.max_total_volume + 1e-9 {
        b.push(format!("volume total : {volume_open:.2} lot(s) ouverts + {:.2} dépasserait {:.2}", s.volume, s.max_total_volume));
    }
    if !b.is_empty() {
        d.verdict = Verdict::Blocked;
        d.reasons.push(format!("{} : entrée bloquée", ev.reason));
        d.reasons.extend(b);
        return d;
    }
    d.verdict = Verdict::Enter;
    d.cid = Some(cid_for(&s.symbol, ev.m1_open_ts));
    d.reasons.push(if count == 0 {
        format!("{} : aucune position V1 ouverte, entrée {}", ev.reason, side_label(side))
    } else {
        format!("{} : {count} position(s) V1 ouverte(s) depuis au moins {} min, nouvelle entrée {}", ev.reason, s.reentry_min, side_label(side))
    });
    d
}

pub fn side_label(s: Side) -> &'static str {
    match s {
        Side::Buy => "BUY",
        Side::Sell => "SELL",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::{Evaluation, Outcome};

    const T0: i64 = 1_765_000_800_000;
    const MIN: i64 = 60_000;

    fn ev(minute: i64, signal: Option<Side>) -> Evaluation {
        let m1 = T0 + minute * MIN;
        Evaluation {
            m1_open_ts: m1,
            m2_open_ts: m1 - m1.rem_euclid(120_000),
            expiry_ts: m1 + 10_000,
            decided_ts: m1 + 10_200,
            m1: None,
            m2: None,
            outcome: if signal.is_some() { Outcome::Signal } else { Outcome::NoSignal },
            signal,
            reason: match signal {
                Some(Side::Buy) => "M1 verte et M2 verte : BUY".into(),
                Some(Side::Sell) => "M1 rouge et M2 rouge : SELL".into(),
                None => "M1 verte et M2 rouge : sens opposés, pas d'entrée".into(),
            },
        }
    }

    fn ok_facts() -> Facts {
        Facts { connected: true, trade_allowed: true, spread_points: Some(8.0), day_net: Some(0.0), data_age_ms: 70, ..Default::default() }
    }

    fn pos(ticket: i64, minute: i64) -> V1Position {
        V1Position { ticket, side: Side::Buy, volume: 0.01, open_ts: T0 + minute * MIN + 10_300 }
    }

    #[test]
    fn first_entry_on_a_signal_and_none_without() {
        let s = V1Settings::default();
        let d = decide(&s, &ev(0, Some(Side::Buy)), &ok_facts());
        assert_eq!(d.verdict, Verdict::Enter, "{:?}", d.reasons);
        assert_eq!(d.side, Some(Side::Buy));
        assert_eq!(d.cid.as_deref(), Some(format!("v1-EURUSD-{}", T0 / MIN).as_str()));
        assert!(is_v1(d.cid.as_deref().unwrap()));
        assert_eq!((d.volume, d.tp_points), (s.volume, s.tp_points));
        let d = decide(&s, &ev(0, Some(Side::Sell)), &ok_facts());
        assert_eq!((d.verdict, d.side), (Verdict::Enter, Some(Side::Sell)));
        let d = decide(&s, &ev(0, None), &ok_facts());
        assert_eq!(d.verdict, Verdict::NoSignal);
        assert!(d.cid.is_none());
        assert!(d.reasons[0].contains("sens opposés"));
    }

    #[test]
    fn re_entry_only_after_ten_minutes_and_with_agreement_repeatedly() {
        let s = V1Settings::default();
        let mut f = ok_facts();
        f.positions = vec![pos(1, 0)];
        f.last_entry_ts = Some(f.positions[0].open_ts);
        // 1 to 9 minutes later: wait, whatever the signal.
        for m in 1..10 {
            let d = decide(&s, &ev(m, Some(Side::Buy)), &f);
            assert_eq!(d.verdict, Verdict::Wait, "minute {m}: {:?}", d.reasons);
            assert!(d.next_entry_ts.is_some());
        }
        // 10 minutes later without agreement: nothing.
        assert_eq!(decide(&s, &ev(10, None), &f).verdict, Verdict::NoSignal);
        // 10 minutes later with agreement: new entry (the first one is not closed).
        let d = decide(&s, &ev(10, Some(Side::Sell)), &f);
        assert_eq!(d.verdict, Verdict::Enter, "{:?}", d.reasons);
        assert_eq!(d.side, Some(Side::Sell));
        // Repeatable: 10 minutes after THAT entry.
        f.positions.push(pos(2, 10));
        f.last_entry_ts = Some(f.positions[1].open_ts);
        assert_eq!(decide(&s, &ev(15, Some(Side::Buy)), &f).verdict, Verdict::Wait);
        assert_eq!(decide(&s, &ev(20, Some(Side::Buy)), &f).verdict, Verdict::Enter);
        // The first position reached its take-profit: the delay counts from the last entry.
        f.positions.remove(0);
        assert_eq!(decide(&s, &ev(19, Some(Side::Buy)), &f).verdict, Verdict::Wait);
        // Every position closed: entry on the next signal.
        f.positions.clear();
        assert_eq!(decide(&s, &ev(11, Some(Side::Buy)), &f).verdict, Verdict::Enter);
    }

    #[test]
    fn the_sixth_position_is_refused_counting_the_account_and_orders_in_flight() {
        let s = V1Settings { max_total_volume: 1.0, ..Default::default() };
        let mut f = ok_facts();
        f.positions = (0..5).map(|i| pos(i, i * 10)).collect();
        let d = decide(&s, &ev(60, Some(Side::Buy)), &f);
        assert_eq!(d.verdict, Verdict::Blocked);
        assert!(d.reasons.iter().any(|r| r.contains("maximum 5")), "{:?}", d.reasons);
        // 4 on the account + 1 sent and not confirmed = 5 too.
        f.positions.pop();
        f.in_flight = 1;
        f.in_flight_volume = 0.01;
        assert_eq!(decide(&s, &ev(60, Some(Side::Buy)), &f).verdict, Verdict::Blocked);
        f.in_flight = 0;
        f.in_flight_volume = 0.0;
        assert_eq!(decide(&s, &ev(60, Some(Side::Buy)), &f).verdict, Verdict::Enter);
        // A lower configured maximum is respected.
        let s3 = V1Settings { max_positions: 3, ..s };
        assert_eq!(decide(&s3, &ev(60, Some(Side::Buy)), &f).verdict, Verdict::Blocked);
    }

    #[test]
    fn each_protection_blocks_with_its_reason() {
        let s = V1Settings::default();
        let e = ev(0, Some(Side::Buy));
        let cases: Vec<(Facts, &str)> = vec![
            (Facts { emergency_stop: Some("bouton".into()), ..ok_facts() }, "arrêt d'urgence"),
            (Facts { connected: false, ..ok_facts() }, "déconnecté"),
            (Facts { trade_allowed: false, ..ok_facts() }, "trading non autorisé"),
            (Facts { spread_points: Some(45.0), ..ok_facts() }, "spread trop élevé"),
            (Facts { spread_points: None, ..ok_facts() }, "spread inconnu"),
            (Facts { day_net: Some(-50.0), ..ok_facts() }, "perte du jour"),
            (Facts { day_net: None, ..ok_facts() }, "résultat du jour inconnu"),
            (Facts { data_age_ms: 21_000, ..ok_facts() }, "rejeu après reconnexion"),
            (Facts { positions: vec![V1Position { ticket: 9, side: Side::Buy, volume: 0.05, open_ts: T0 - 20 * MIN }], ..ok_facts() }, "volume total"),
        ];
        for (f, why) in cases {
            let d = decide(&s, &e, &f);
            assert_eq!(d.verdict, Verdict::Blocked, "{why}");
            assert!(d.cid.is_none());
            assert!(d.reasons.iter().any(|r| r.contains(why)), "{why}: {:?}", d.reasons);
        }
        // A decision taken too long after the end of the window (broker time).
        let mut late = e.clone();
        late.decided_ts = late.expiry_ts + 6_000;
        let d = decide(&s, &late, &ok_facts());
        assert!(d.reasons.iter().any(|r| r.contains("après la fin de la fenêtre")), "{:?}", d.reasons);
    }

    #[test]
    fn the_same_minute_always_gives_the_same_order_id() {
        let s = V1Settings::default();
        let a = decide(&s, &ev(3, Some(Side::Buy)), &ok_facts()).cid;
        let b = decide(&s, &ev(3, Some(Side::Sell)), &ok_facts()).cid;
        let c = decide(&s, &ev(4, Some(Side::Buy)), &ok_facts()).cid;
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.unwrap().len() <= 31, "commentaire MT5 limité à 31 caractères");
    }
}
