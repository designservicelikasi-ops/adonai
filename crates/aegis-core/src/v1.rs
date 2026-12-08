//! AEGIS V1 in the engine (phase 3): the V1 strategy (`aegis-v1`) runs on every LIVE tick
//! accepted for its symbol and explains each decision. It sends NO order: in this version a
//! decision "Enter" is recorded as « entrerait » only. Sending orders on a demo account is
//! phase 5 of the V1 plan and is not implemented here.
//!
//! - Settings: `<data_dir>/v1-settings.json` (validated, saved atomically); state:
//!   `<data_dir>/v1-state.json` (last minute evaluated, last entry).
//! - History ticks (collection) and late ticks never reach V1: only live, in-order ticks.
//! - A disconnection or ticks reported missing by the sequencer = data gap: the candles in
//!   progress lose their known opening (no signal until fresh candles).
//! - Positions are counted from the account (broker snapshot, MT5 comment starting `v1-`).

use crate::engine::Engine;
use aegis_types::*;
use aegis_v1::{decide, is_v1, Decision, Evaluation, Facts, LiveCandles, SignalEngine, V1Mode, V1Position, V1Settings, V1State, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::VecDeque;
use std::path::Path;

const KEEP: usize = 120;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct V1DecisionView {
    pub evaluation: Option<Evaluation>,
    pub decision: Option<Decision>,
    /// What was done with it: « observation : entrerait BUY (aucun ordre envoyé) », ...
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct V1Counts {
    pub evaluations: u64,
    pub signals: u64,
    pub no_signal: u64,
    pub missed: u64,
    pub would_enter: u64,
    pub waits: u64,
    pub blocked: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct V1View {
    pub settings: V1Settings,
    /// Problem with the saved settings or state file (V1 does not run while set).
    pub error: Option<String>,
    /// What this version really does with the decisions.
    pub execution: String,
    pub live: Option<LiveCandles>,
    pub positions: Vec<V1Position>,
    pub last_entry_ts: Option<i64>,
    pub last_evaluated_m1: Option<i64>,
    pub counts: V1Counts,
    pub decisions: Vec<V1DecisionView>,
}

pub struct V1Runner {
    pub settings: V1Settings,
    pub state: V1State,
    pub signal: SignalEngine,
    pub error: Option<String>,
    pub decisions: VecDeque<V1DecisionView>,
    pub counts: V1Counts,
}

impl Default for V1Runner {
    fn default() -> Self {
        let settings = V1Settings::default();
        V1Runner {
            signal: SignalEngine::new(settings.window_ms(), settings.max_tick_gap_s as i64 * 1_000, None),
            state: V1State { symbol: settings.symbol.clone(), ..Default::default() },
            settings,
            error: None,
            decisions: VecDeque::new(),
            counts: V1Counts::default(),
        }
    }
}

impl V1Runner {
    /// Reads the saved settings and state. A bad file is reported and V1 stays stopped: the
    /// file is left as it is, nothing is guessed.
    pub fn load(data_dir: &Path) -> V1Runner {
        let mut r = V1Runner::default();
        match V1Settings::load(data_dir) {
            Ok(Some(s)) => r.settings = s,
            Ok(None) => {}
            Err(e) => {
                r.error = Some(format!("paramètres V1 : {e}"));
                return r;
            }
        }
        match V1State::load(data_dir, &r.settings.symbol) {
            Ok(st) => r.state = st,
            Err(e) => {
                r.error = Some(format!("état V1 : {e}"));
                return r;
            }
        }
        r.signal = SignalEngine::new(r.settings.window_ms(), r.settings.max_tick_gap_s as i64 * 1_000, r.state.last_evaluated_m1);
        r
    }

    fn push(&mut self, d: V1DecisionView) {
        self.decisions.push_back(d);
        while self.decisions.len() > KEEP {
            self.decisions.pop_front();
        }
    }
}

impl Engine {
    fn v1_positions(&self) -> Vec<V1Position> {
        let sym = &self.v1.settings.symbol;
        self.positions
            .iter()
            .filter(|p| &p.symbol == sym && is_v1(&p.comment))
            .map(|p| V1Position { ticket: p.ticket, side: p.side, volume: p.volume, open_ts: p.open_ts })
            .collect()
    }

    /// Data interrupted for the V1 symbol (disconnection, ticks missing).
    pub(crate) fn v1_gap(&mut self, symbol: Option<&str>) {
        if symbol.is_none_or(|s| s == self.v1.settings.symbol) {
            self.v1.signal.mark_gap();
        }
    }

    /// A live tick, accepted in order by the sequencer.
    pub(crate) fn v1_on_tick(&mut self, symbol: &str, tick: &aegis_tick::RichTick, now: TimestampMs) {
        if self.v1.error.is_some() || symbol != self.v1.settings.symbol {
            return;
        }
        let evaluations = self.v1.signal.on_tick(tick.ts_ms, tick.bid);
        if evaluations.is_empty() {
            return;
        }
        let point = self.specs.get(symbol).map(|s| s.point).unwrap_or(0.0);
        for ev in evaluations {
            let facts = Facts {
                connected: self.conn.is_some(),
                trade_allowed: self.account.as_ref().is_some_and(|a| a.trade_allowed),
                emergency_stop: self.risk.kill_state().active.then(|| self.risk.kill_state().reason.clone()),
                positions: self.v1_positions(),
                in_flight: 0,
                in_flight_volume: 0.0,
                spread_points: (point > 0.0 && tick.ask >= tick.bid).then(|| ((tick.ask - tick.bid) / point * 10.0).round() / 10.0),
                data_age_ms: now - tick.ts_ms,
                day_net: match (&self.accounting, &self.account) {
                    (Some(acc), Some(a)) if acc.login == a.login => Some(acc.day.net_pnl(a.equity)),
                    _ => None,
                },
                last_entry_ts: self.v1.state.last_entry_ts,
            };
            let d = decide(&self.v1.settings, &ev, &facts);
            let c = &mut self.v1.counts;
            c.evaluations += 1;
            match ev.outcome {
                aegis_v1::Outcome::Signal => c.signals += 1,
                aegis_v1::Outcome::NoSignal => c.no_signal += 1,
                aegis_v1::Outcome::Missed => c.missed += 1,
            }
            let action = match d.verdict {
                Verdict::Enter => {
                    c.would_enter += 1;
                    format!(
                        "observation : entrerait {} {} lot(s), TP {} points ({}) — aucun ordre envoyé (mode {}, envoi des ordres non implémenté en phase 3)",
                        d.side.map(aegis_v1::entry::side_label).unwrap_or("?"),
                        d.volume,
                        d.tp_points,
                        d.cid.clone().unwrap_or_default(),
                        self.v1.settings.mode.label()
                    )
                }
                Verdict::Wait => {
                    c.waits += 1;
                    "attente du délai de nouvelle entrée".into()
                }
                Verdict::Blocked => {
                    c.blocked += 1;
                    "entrée bloquée".into()
                }
                Verdict::NoSignal => "pas d'entrée".into(),
            };
            let line = format!("V1 {} : {} → {}", aegis_v1::signal::hms(ev.m1_open_ts), d.reasons.join(" ; "), action);
            match d.verdict {
                Verdict::Enter => self.log("info", "v1", line),
                Verdict::Blocked => self.log("warn", "v1", line),
                _ => {}
            }
            self.v1.state.last_evaluated_m1 = Some(ev.m1_open_ts);
            self.v1.push(V1DecisionView { evaluation: Some(ev), decision: Some(d), action });
        }
        if let Err(e) = self.v1.state.save(&self.cfg.engine.data_dir) {
            self.log("error", "v1", format!("état V1 non enregistré : {e}"));
        }
        self.cache.dirty = true;
    }

    pub(crate) async fn cmd_v1_settings(&mut self, s: V1Settings) -> crate::command::Reply {
        s.validate()?;
        if s.mode == V1Mode::Demo {
            return Err("mode DÉMO : l'envoi des ordres V1 n'est pas encore implémenté (phase 5) ; seul le mode BACKTEST est disponible".into());
        }
        let dir = self.cfg.engine.data_dir.clone();
        s.save(&dir)?;
        let before = std::mem::replace(&mut self.v1.settings, s.clone());
        if before.symbol != s.symbol {
            self.v1.state = V1State { symbol: s.symbol.clone(), ..Default::default() };
            self.v1.decisions.clear();
            self.v1.counts = V1Counts::default();
        }
        if before.symbol != s.symbol || before.window_s != s.window_s || before.max_tick_gap_s != s.max_tick_gap_s {
            // New candle reading: the candles in progress are read again from fresh data.
            self.v1.signal = SignalEngine::new(s.window_ms(), s.max_tick_gap_s as i64 * 1_000, self.v1.state.last_evaluated_m1);
        }
        self.v1.error = None;
        self.audit("user", "v1_settings", json!({ "before": before, "after": s })).await;
        self.log("info", "v1", format!("paramètres V1 enregistrés : {} fenêtre {} s, TP {} points, volume {}, {} positions max", s.symbol, s.window_s, s.tp_points, s.volume, s.max_positions));
        self.cache.dirty = true;
        Ok("paramètres V1 enregistrés".into())
    }

    pub(crate) fn v1_view(&self) -> V1View {
        V1View {
            settings: self.v1.settings.clone(),
            error: self.v1.error.clone(),
            execution: format!(
                "mode {} : décisions calculées et expliquées, AUCUN ordre envoyé (l'exécution en démo est la phase 5, pas encore implémentée)",
                self.v1.settings.mode.label()
            ),
            live: self.v1.signal.live(),
            positions: self.v1_positions(),
            last_entry_ts: self.v1.state.last_entry_ts,
            last_evaluated_m1: self.v1.state.last_evaluated_m1,
            counts: self.v1.counts.clone(),
            decisions: self.v1.decisions.iter().rev().cloned().collect(),
        }
    }
}
