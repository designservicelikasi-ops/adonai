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
    /// Last V1 backtest (phase 4; the full report is in `<data_dir>/v1-backtest-last.json`).
    pub backtest: Option<aegis_v1::backtest::BacktestReport>,
    pub backtest_running: bool,
}

pub struct V1Runner {
    pub settings: V1Settings,
    pub state: V1State,
    pub signal: SignalEngine,
    pub error: Option<String>,
    pub decisions: VecDeque<V1DecisionView>,
    pub counts: V1Counts,
    pub backtest: Option<Box<aegis_v1::backtest::BacktestReport>>,
    pub backtest_running: bool,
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
            backtest: None,
            backtest_running: false,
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
            backtest: self.v1.backtest.as_deref().cloned(),
            backtest_running: self.v1.backtest_running,
        }
    }
}

// ---------------------------------------------------------------- backtest (phase 4)

/// Backtest of V1 on the archived ticks. Empty `symbol` = the symbol of the V1 settings;
/// `settings` absent = the saved V1 settings; `to_ms` 0 = now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct V1BacktestRequest {
    pub symbol: String,
    pub from_ms: i64,
    pub to_ms: i64,
    /// Round-turn commission per lot, account currency (check the account's conditions).
    pub commission_per_lot: f64,
    pub initial_balance: f64,
    /// Hour (UTC) of the broker's daily rollover (swap).
    pub rollover_utc_hour: u32,
    pub settings: Option<V1Settings>,
}

impl Default for V1BacktestRequest {
    fn default() -> Self {
        V1BacktestRequest { symbol: String::new(), from_ms: 0, to_ms: 0, commission_per_lot: 0.0, initial_balance: 1_000.0, rollover_utc_hour: 22, settings: None }
    }
}

/// Trades kept in the view (the file keeps them all).
const VIEW_TRADES: usize = 300;

pub(crate) type V1BacktestOutcome = Result<Box<aegis_v1::backtest::BacktestReport>, String>;

fn run_v1_backtest(root: &Path, symbol: &str, from: i64, to: i64, join_ms: i64, s: &V1Settings, mut p: aegis_v1::backtest::BacktestParams) -> V1BacktestOutcome {
    use aegis_tick::TickSource;
    let lab = aegis_ticklab::TickLab::open(root).map_err(|e| format!("archive des ticks illisible : {e}"))?;
    let mut ticks = lab.read_range(symbol, from, to).map_err(|e| format!("archive des ticks : {e}"))?;
    let simulated = ticks.iter().filter(|t| t.source == TickSource::Simulated).count();
    let mut notes = Vec::new();
    if simulated < ticks.len() {
        ticks.retain(|t| t.source != TickSource::Simulated);
        if simulated > 0 {
            notes.push(format!("{simulated} tick(s) du simulateur écartés (seuls les ticks du broker sont utilisés)"));
        }
    } else if simulated > 0 {
        notes.push("données SIMULÉES (adaptateur de test) : ce backtest ne dit rien du marché réel".to_string());
    }
    let bt: Vec<aegis_v1::backtest::BtTick> = ticks.iter().map(|t| aegis_v1::backtest::BtTick { ts: t.ts_ms, bid: t.bid, ask: t.ask }).collect();
    if let (Some(a), Some(b)) = (bt.first().map(|t| t.ts), bt.last().map(|t| t.ts)) {
        let cov = lab.coverage(symbol, a, b, join_ms);
        // Holes strictly inside the data read (before the first / after the last tick there is
        // nothing to replay anyway).
        p.gaps = cov.missing.iter().filter(|(x, y)| *x > a && *y < b).copied().collect();
        if cov.duplicates > 0 {
            notes.push(format!("{} tick(s) en double dans l'archive, éliminés à la lecture", cov.duplicates));
        }
        if !cov.unreadable.is_empty() {
            return Err(format!("lots illisibles dans l'archive : {}", cov.unreadable.join(", ")));
        }
    }
    let mut r = aegis_v1::backtest::run(symbol, s, &p, &bt)?;
    r.data_notes.extend(notes);
    Ok(Box::new(r))
}

impl Engine {
    pub(crate) fn start_v1_backtest(&mut self, req: V1BacktestRequest, reply: tokio::sync::oneshot::Sender<crate::command::Reply>) {
        let fail = |reply: tokio::sync::oneshot::Sender<crate::command::Reply>, e: String| {
            let _ = reply.send(Err(e));
        };
        if self.v1.backtest_running {
            return fail(reply, "un backtest V1 est déjà en cours".into());
        }
        let Some(lab) = &self.tick.lab else {
            return fail(reply, "archive des ticks indisponible".into());
        };
        let root = lab.root.clone();
        let s = req.settings.clone().unwrap_or_else(|| self.v1.settings.clone());
        let symbol = if req.symbol.is_empty() { s.symbol.clone() } else { req.symbol.clone() };
        let Some(spec) = self.specs.get(&symbol).cloned() else {
            return fail(reply, format!("fiche de l'instrument {symbol} inconnue : connectez le terminal au moins une fois"));
        };
        let to = if req.to_ms > 0 { req.to_ms } else { now_ms() };
        if req.from_ms <= 0 || req.from_ms >= to {
            return fail(reply, "période invalide (début avant la fin, en ms UTC)".into());
        }
        let p = aegis_v1::backtest::BacktestParams {
            point: spec.point,
            tick_size: spec.tick_size,
            tick_value: spec.tick_value,
            commission_per_lot: req.commission_per_lot,
            swap_long: spec.swap_long,
            swap_short: spec.swap_short,
            rollover_utc_hour: req.rollover_utc_hour,
            initial_balance: req.initial_balance,
            day_offset_ms: self.accounting.as_ref().map(|a| a.day.day_offset_ms).unwrap_or(0),
            gaps: Vec::new(),
        };
        if let Err(e) = p.validate() {
            return fail(reply, e);
        }
        let s = V1Settings { symbol: symbol.clone(), mode: V1Mode::Backtest, ..s };
        if let Err(e) = s.validate() {
            return fail(reply, e);
        }
        let join_ms = self.cfg.collect.join_s * 1_000;
        self.v1.backtest_running = true;
        self.log("info", "v1", format!("backtest V1 lancé : {symbol} du {} au {}", format_ts(req.from_ms), format_ts(to)));
        let tx = self.internal_tx.clone();
        let from = req.from_ms;
        tokio::task::spawn_blocking(move || {
            let outcome = run_v1_backtest(&root, &symbol, from, to, join_ms, &s, p);
            let _ = tx.blocking_send(crate::command::Internal::V1BacktestDone { reply, outcome });
        });
    }

    pub(crate) async fn on_v1_backtest_done(&mut self, outcome: V1BacktestOutcome) -> crate::command::Reply {
        self.v1.backtest_running = false;
        let mut r = match outcome {
            Ok(r) => r,
            Err(e) => {
                self.log("error", "v1", format!("backtest V1 en échec : {e}"));
                return Err(e);
            }
        };
        let path = self.cfg.engine.data_dir.join("v1-backtest-last.json");
        match serde_json::to_vec_pretty(&r) {
            Ok(bytes) => {
                if let Err(e) = std::fs::write(&path, bytes) {
                    self.log("warn", "v1", format!("rapport de backtest V1 non enregistré ({}) : {e}", path.display()));
                }
            }
            Err(e) => self.log("warn", "v1", format!("rapport de backtest V1 non sérialisé : {e}")),
        }
        self.audit(
            "user",
            "v1_backtest",
            json!({ "symbol": r.symbol, "from": r.first_tick_ts, "to": r.last_tick_ts, "ticks": r.ticks, "status": r.status, "entries": r.counts.entries, "take_profits": r.take_profits, "still_open": r.still_open, "realised_net": r.realised_net, "open_net": r.open_net, "max_drawdown": r.max_drawdown }),
        )
        .await;
        let msg = format!("backtest V1 terminé ({} ticks) : {}", r.ticks, r.summary);
        self.log("info", "v1", msg.clone());
        if r.trades.len() > VIEW_TRADES {
            let cut = r.trades.len() - VIEW_TRADES;
            r.trades.drain(..cut);
        }
        self.v1.backtest = Some(r);
        self.cache.dirty = true;
        Ok(msg)
    }
}
