//! AEGIS V1 in the engine: the V1 strategy (`aegis-v1`) runs on every LIVE tick accepted for
//! its symbol and explains each decision.
//!
//! - Mode BACKTEST (default): a decision "Enter" is recorded as « entrerait » only, no order.
//! - Mode DÉMO (phase 5): the entry is SENT to the terminal — market order, fixed volume,
//!   take-profit, NO individual stop-loss (V1 rule) — only when the engine is in DEMO AUTO and
//!   the connected account is a DEMO account (or the simulator). The decision and the order
//!   are recorded before sending; the client id is derived from the minute evaluated
//!   (`v1-<symbol>-<minute>`), so a minute can never give two orders, even after a restart.
//!   Orders sent and not confirmed yet count as positions until the account shows them.
//! - Mode RÉEL: locked (refused by the settings validation).
//! - Settings: `<data_dir>/v1-settings.json` (validated, saved atomically); state:
//!   `<data_dir>/v1-state.json` (last minute evaluated, last entry).
//! - History ticks (collection) and late ticks never reach V1: only live, in-order ticks.
//! - A disconnection or ticks reported missing by the sequencer = data gap: the candles in
//!   progress lose their known opening (no signal until fresh candles).
//! - Positions are counted from the account (broker snapshot, magic AEGIS, MT5 comment
//!   starting `v1-`). V1 never closes a position; the missing-stop guard and the position
//!   manager leave V1 positions alone (recorded exemption, see `guardian.rs`).

use crate::engine::Engine;
use aegis_execution::ExecEvent;
use aegis_types::*;
use aegis_v1::{decide, is_v1, Decision, Evaluation, Facts, LiveCandles, SignalEngine, V1Mode, V1Position, V1Settings, V1State, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

const KEEP: usize = 120;
/// A filled V1 order keeps counting as a position until the broker snapshot shows it, at most
/// this long (snapshots arrive every few seconds).
const FILLED_WAIT_MS: i64 = 60_000;
/// Strategy id of V1 in the database (decisions, orders).
pub const V1_STRATEGY_ID: &str = "aegis-v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct V1DecisionView {
    pub evaluation: Option<Evaluation>,
    pub decision: Option<Decision>,
    /// What was done with it: « observation : entrerait BUY (aucun ordre envoyé) », « ordre … ENVOYÉ », ...
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct V1Counts {
    pub evaluations: u64,
    pub signals: u64,
    pub no_signal: u64,
    pub missed: u64,
    /// Entries decided in mode BACKTEST (observation only).
    pub would_enter: u64,
    pub waits: u64,
    pub blocked: u64,
    /// Mode DÉMO: orders handed to the terminal.
    pub sent: u64,
    /// Mode DÉMO: entries decided but not sent (engine mode, account, recording or sending failed).
    pub not_sent: u64,
    pub filled: u64,
    pub rejected: u64,
    /// V1 positions closed (closing deal seen), of which at the take-profit.
    pub closed: u64,
    pub closed_tp: u64,
}

/// One V1 order sent in mode DÉMO and what became of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct V1OrderView {
    pub cid: String,
    /// Engine clock (UTC) when sent.
    pub sent_ms: i64,
    pub side: Side,
    pub volume: f64,
    /// Price of the tick that triggered the decision (Ask for BUY, Bid for SELL).
    pub price: f64,
    pub tp: f64,
    /// envoyé | exécuté | rejeté | inconnu | non exécuté | fermé
    pub status: String,
    pub ticket: Option<i64>,
    pub fill_price: Option<f64>,
    /// Net result of the closing deal(s) (profit + swap + commission + fees).
    pub result: Option<f64>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct V1View {
    pub settings: V1Settings,
    /// Problem with the saved settings or state file (V1 does not run while set).
    pub error: Option<String>,
    /// What this version really does with the decisions.
    pub execution: String,
    /// Mode DÉMO: why orders cannot be sent right now (`None` = they can).
    pub execution_block: Option<String>,
    pub live: Option<LiveCandles>,
    pub positions: Vec<V1Position>,
    /// V1 orders sent and not yet visible on the account.
    pub in_flight: u32,
    pub last_entry_ts: Option<i64>,
    pub last_evaluated_m1: Option<i64>,
    pub counts: V1Counts,
    pub decisions: Vec<V1DecisionView>,
    /// Orders sent in mode DÉMO since the engine started (most recent first).
    pub orders: Vec<V1OrderView>,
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
    /// Filled orders not yet seen on the account: cid -> (volume, engine time of the fill).
    filled: HashMap<String, (f64, i64)>,
    /// Orders sent: cid -> (last entry time before this one, this entry's time), to restore
    /// the re-entry clock if the order is not executed.
    entry_before: HashMap<String, (Option<i64>, i64)>,
    /// V1 positions whose missing stop has been reported as exempted.
    unguarded: HashSet<i64>,
    orders: VecDeque<V1OrderView>,
    strategy_row: bool,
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
            filled: HashMap::new(),
            entry_before: HashMap::new(),
            unguarded: HashSet::new(),
            orders: VecDeque::new(),
            strategy_row: false,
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

    fn order_mut(&mut self, cid: &str) -> Option<&mut V1OrderView> {
        self.orders.iter_mut().rev().find(|o| o.cid == cid)
    }
}

fn round_to(x: f64, digits: u32) -> f64 {
    let f = 10f64.powi(digits.min(10) as i32);
    (x * f).round() / f
}

impl Engine {
    fn v1_positions(&self) -> Vec<V1Position> {
        let sym = &self.v1.settings.symbol;
        let magic = self.cfg.execution.magic;
        self.positions
            .iter()
            .filter(|p| &p.symbol == sym && p.magic == magic && is_v1(&p.comment))
            .map(|p| V1Position { ticket: p.ticket, side: p.side, volume: p.volume, open_ts: p.open_ts })
            .collect()
    }

    /// V1 orders sent whose position is not on the account yet: unsettled orders (sent,
    /// unknown) and filled orders the next snapshot has not shown yet. Counted as positions.
    fn v1_in_flight(&mut self, now: TimestampMs) -> (u32, f64) {
        let magic = self.cfg.execution.magic;
        let positions = &self.positions;
        let on_account = |cid: &str| positions.iter().any(|p| p.comment == cid && p.magic == magic);
        self.v1.filled.retain(|cid, (_, at)| !on_account(cid) && now - *at < FILLED_WAIT_MS);
        let mut n = 0u32;
        let mut volume = 0.0;
        for (cid, v) in self.executor.unsettled_entries() {
            if is_v1(&cid) && !on_account(&cid) && !self.v1.filled.contains_key(&cid) {
                n += 1;
                volume += v;
            }
        }
        for (v, _) in self.v1.filled.values() {
            n += 1;
            volume += v;
        }
        (n, volume)
    }

    /// Mode DÉMO: why no V1 order can be sent right now (`None` = it can).
    fn v1_execution_block(&self) -> Option<String> {
        if self.mode != Mode::DemoAuto {
            return Some(format!("moteur en mode {} : les ordres V1 DÉMO ne partent qu'en mode DEMO AUTO", self.mode.label()));
        }
        let sim = self.terminal() == Some(TerminalKind::Simulator);
        match &self.account {
            None => return Some("informations du compte non reçues".into()),
            Some(a) if a.trade_mode != AccountTradeMode::Demo && !sim => {
                return Some(format!("le compte connecté n'est pas un compte DÉMO ({:?}) : V1 n'envoie aucun ordre", a.trade_mode));
            }
            _ => {}
        }
        if !self.db_ok {
            return Some("base de données indisponible : un ordre non enregistré ne part jamais".into());
        }
        if !self.specs.get(&self.v1.settings.symbol).is_some_and(|s| s.point > 0.0) {
            return Some(format!("spécification de {} inconnue", self.v1.settings.symbol));
        }
        let d = self.permit(aegis_autonomy::Capability::OpenPositions, aegis_autonomy::Requester::Strategy);
        if !d.allowed {
            return Some(format!("permission d'ouvrir des positions refusée : {}", d.reason));
        }
        None
    }

    /// Data interrupted for the V1 symbol (disconnection, ticks missing).
    pub(crate) fn v1_gap(&mut self, symbol: Option<&str>) {
        if symbol.is_none_or(|s| s == self.v1.settings.symbol) {
            self.v1.signal.mark_gap();
        }
    }

    /// A live tick, accepted in order by the sequencer.
    pub(crate) async fn v1_on_tick(&mut self, symbol: &str, tick: &aegis_tick::RichTick, now: TimestampMs) {
        if self.v1.error.is_some() || symbol != self.v1.settings.symbol {
            return;
        }
        let evaluations = self.v1.signal.on_tick(tick.ts_ms, tick.bid);
        if evaluations.is_empty() {
            return;
        }
        let point = self.specs.get(symbol).map(|s| s.point).unwrap_or(0.0);
        for ev in evaluations {
            let (in_flight, in_flight_volume) = self.v1_in_flight(now);
            let facts = Facts {
                connected: self.conn.is_some(),
                trade_allowed: self.account.as_ref().is_some_and(|a| a.trade_allowed),
                emergency_stop: self.risk.kill_state().active.then(|| self.risk.kill_state().reason.clone()),
                positions: self.v1_positions(),
                in_flight,
                in_flight_volume,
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
            // The minute is marked evaluated BEFORE anything is sent: a restart never
            // evaluates it again (and the client id forbids a second order anyway).
            self.v1.state.last_evaluated_m1 = Some(ev.m1_open_ts);
            let action = match d.verdict {
                Verdict::Enter => match self.v1.settings.mode {
                    V1Mode::Demo => match self.v1_execution_block() {
                        Some(why) => {
                            self.v1.counts.not_sent += 1;
                            format!("entrée {} NON envoyée : {why}", d.side.map(aegis_v1::entry::side_label).unwrap_or("?"))
                        }
                        None => self.v1_send(&ev, &d, tick, now).await,
                    },
                    _ => {
                        self.v1.counts.would_enter += 1;
                        format!(
                            "observation : entrerait {} {} lot(s), TP {} points ({}) — aucun ordre envoyé (mode {})",
                            d.side.map(aegis_v1::entry::side_label).unwrap_or("?"),
                            d.volume,
                            d.tp_points,
                            d.cid.clone().unwrap_or_default(),
                            self.v1.settings.mode.label()
                        )
                    }
                },
                Verdict::Wait => {
                    self.v1.counts.waits += 1;
                    "attente du délai de nouvelle entrée".into()
                }
                Verdict::Blocked => {
                    self.v1.counts.blocked += 1;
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
            self.v1.push(V1DecisionView { evaluation: Some(ev), decision: Some(d), action });
        }
        if let Err(e) = self.v1.state.save(&self.cfg.engine.data_dir) {
            self.log("error", "v1", format!("état V1 non enregistré : {e}"));
        }
        self.cache.dirty = true;
    }

    /// Mode DÉMO: record the decision and the order, save the re-entry clock, then send.
    /// Returns what was done, for the decision list.
    async fn v1_send(&mut self, ev: &Evaluation, d: &Decision, tick: &aegis_tick::RichTick, now: TimestampMs) -> String {
        let (Some(cid), Some(side)) = (d.cid.clone(), d.side) else { return "décision incomplète : rien envoyé".into() };
        let symbol = self.v1.settings.symbol.clone();
        let Some(spec) = self.specs.get(&symbol).cloned() else { return "spécification inconnue : rien envoyé".into() };
        let price = if side == Side::Buy { tick.ask } else { tick.bid };
        let tp = round_to(price + side.sign() * d.tp_points * spec.point, spec.digits);
        let label = aegis_v1::entry::side_label(side);
        let not_sent = |e: &mut Engine, why: String| {
            e.v1.counts.not_sent += 1;
            format!("entrée {label} NON envoyée : {why}")
        };

        // 1. The decision is recorded first (its id is the order id: one per minute).
        if !self.v1.strategy_row {
            let row = aegis_data::StrategyRow { strategy_id: V1_STRATEGY_ID.into(), name: "AEGIS V1 (M1/M2)".into(), stage: "demo".into(), enabled: true, config: json!({}) };
            match self.store.upsert_strategy(&row).await {
                Ok(()) => self.v1.strategy_row = true,
                Err(e) => return not_sent(self, format!("stratégie V1 non enregistrée en base : {e}")),
            }
        }
        let record = aegis_data::DecisionRecord {
            decision_id: cid.clone(),
            ts_ms: now,
            symbol: symbol.clone(),
            strategy_id: V1_STRATEGY_ID.into(),
            side,
            mode: "v1_demo".into(),
            signal: json!({ "evaluation": ev, "decision": d, "price": price, "tp": tp, "settings": self.v1.settings }),
            outcome: "approved".into(),
            verdict: None,
        };
        if let Err(e) = self.store.insert_decision(&record).await {
            return not_sent(self, format!("décision non enregistrée ({e}) — aucun ordre sans trace, et jamais deux ordres pour la même minute"));
        }
        // 2. The order is recorded (status authorized) and checked.
        let deviation = self.v1.settings.max_slippage_points;
        let body = match self.executor.submit_v1_entry(&cid, &symbol, side, d.volume, price, tp, deviation, spec.point, now).await {
            Ok(b) => b,
            Err(e) => return not_sent(self, format!("ordre refusé avant envoi : {e}")),
        };
        // 3. The re-entry clock is saved before sending (a restart must not forget the entry).
        let before = self.v1.state.last_entry_ts;
        self.v1.state.last_entry_ts = Some(d.at_ts);
        if let Err(e) = self.v1.state.save(&self.cfg.engine.data_dir) {
            self.v1.state.last_entry_ts = before;
            let _ = self.executor.mark_send_failed(&cid, "état V1 non enregistré").await;
            return not_sent(self, format!("état V1 non enregistré : {e}"));
        }
        // 4. Sent.
        match self.send_order(body) {
            Ok(()) => {
                self.latency.on_sent(&cid, &symbol, "open", None, now_ms());
                let _ = self.executor.mark_sent(&cid).await;
                self.inflight.insert(cid.clone(), symbol.clone());
                self.v1.entry_before.insert(cid.clone(), (before, d.at_ts));
                self.v1.counts.sent += 1;
                self.v1.orders.push_back(V1OrderView {
                    cid: cid.clone(),
                    sent_ms: now,
                    side,
                    volume: d.volume,
                    price,
                    tp,
                    status: "envoyé".into(),
                    ticket: None,
                    fill_price: None,
                    result: None,
                    message: String::new(),
                });
                while self.v1.orders.len() > KEEP {
                    self.v1.orders.pop_front();
                }
                self.audit("v1", "v1_order_sent", json!({ "cid": cid, "symbol": symbol, "side": side, "volume": d.volume, "price": price, "tp": tp, "sl": 0.0, "deviation_points": deviation })).await;
                format!("ordre {cid} ENVOYÉ : {label} {} lot(s) {symbol} au prix du tick {price}, TP {tp}, sans stop-loss (règle V1) — compte DÉMO", d.volume)
            }
            Err(why) => {
                let _ = self.executor.mark_send_failed(&cid, &why).await;
                self.v1.state.last_entry_ts = before;
                let _ = self.v1.state.save(&self.cfg.engine.data_dir);
                not_sent(self, why)
            }
        }
    }

    /// Outcome of an order (called for every execution event; only V1 orders are handled).
    pub(crate) async fn v1_on_exec_event(&mut self, ev: &ExecEvent) {
        let now = now_ms();
        let (cid, status, ticket, fill, message, settled_ok, settled_ko) = match ev {
            ExecEvent::Filled { cid, ticket, price, volume, .. } if is_v1(cid) => {
                self.v1.filled.insert(cid.clone(), (*volume, now));
                (cid, "exécuté", Some(*ticket), Some(*price), String::new(), true, false)
            }
            ExecEvent::ReconciledFilled { cid, ticket } if is_v1(cid) => (cid, "exécuté", Some(*ticket), None, "constaté sur le compte (réconciliation)".to_string(), true, false),
            ExecEvent::Rejected { cid, retcode, message } if is_v1(cid) => (cid, "rejeté", None, None, format!("code {retcode} : {message}"), false, true),
            ExecEvent::ReconciledNotExecuted { cid } if is_v1(cid) => (cid, "non exécuté", None, None, "absent du compte (réconciliation)".to_string(), false, true),
            ExecEvent::TimedOut { cid } if is_v1(cid) => (cid, "inconnu", None, None, "aucune réponse du terminal : compté comme position jusqu'à la réconciliation".to_string(), false, false),
            _ => return,
        };
        if settled_ok {
            self.v1.counts.filled += 1;
            self.v1.entry_before.remove(cid);
        }
        if settled_ko {
            self.v1.counts.rejected += 1;
            // Nothing was executed: the re-entry clock goes back to the previous entry.
            if let Some((before, this)) = self.v1.entry_before.remove(cid) {
                if self.v1.state.last_entry_ts == Some(this) {
                    self.v1.state.last_entry_ts = before;
                    if let Err(e) = self.v1.state.save(&self.cfg.engine.data_dir) {
                        self.log("error", "v1", format!("état V1 non enregistré : {e}"));
                    }
                }
            }
        }
        if let Some(o) = self.v1.order_mut(cid) {
            o.status = status.into();
            if ticket.is_some() {
                o.ticket = ticket;
            }
            if fill.is_some() {
                o.fill_price = fill;
            }
            o.message = message.clone();
        }
        let level = if settled_ok { "info" } else { "warn" };
        self.log(level, "v1", format!("V1 ordre {cid} : {status}{}{}", ticket.map(|t| format!(", ticket {t}")).unwrap_or_default(), if message.is_empty() { String::new() } else { format!(" — {message}") }));
        self.cache.dirty = true;
    }

    /// A closing deal: a V1 position closed (at its take-profit, by hand, by the emergency
    /// stop policy...). V1 itself never closes a position.
    pub(crate) fn v1_on_deal(&mut self, d: &Deal) {
        if !is_v1(&d.origin) {
            return;
        }
        let tp = d.comment.to_ascii_lowercase().contains("tp");
        self.v1.counts.closed += 1;
        if tp {
            self.v1.counts.closed_tp += 1;
        }
        if let Some(o) = self.v1.order_mut(&d.origin) {
            o.status = "fermé".into();
            o.result = Some(o.result.unwrap_or(0.0) + d.net());
            if o.ticket.is_none() {
                o.ticket = Some(d.position_ticket);
            }
        }
        self.log("info", "v1", format!(
            "V1 position {} ({}) fermée{} à {} : résultat net {:+.2}",
            d.position_ticket,
            d.origin,
            if tp { " au take-profit" } else { "" },
            d.price,
            d.net()
        ));
        self.cache.dirty = true;
    }

    /// Explicit exemption of the missing-stop guard for V1 positions, recorded once per position.
    pub(crate) async fn v1_note_unguarded(&mut self, v1: &[Position]) {
        let open: HashSet<i64> = v1.iter().map(|p| p.ticket).collect();
        self.v1.unguarded.retain(|t| open.contains(t));
        for p in v1 {
            if self.v1.unguarded.insert(p.ticket) {
                self.audit("v1", "v1_stop_guard_exempt", json!({ "ticket": p.ticket, "symbol": p.symbol, "comment": p.comment, "sl": p.sl, "tp": p.tp })).await;
                self.log("info", "v1", format!(
                    "position V1 {} ({} {} {} lot(s), TP {}) : garde du stop-loss non appliquée — V1 n'a pas de stop individuel par conception ; protections globales V1 actives",
                    p.ticket, p.symbol, p.side, p.volume, p.tp
                ));
            }
        }
    }

    pub(crate) async fn cmd_v1_settings(&mut self, s: V1Settings) -> crate::command::Reply {
        s.validate()?;
        if s.mode == V1Mode::Demo {
            // Refused on anything but a demo account (or the simulator). Checked again before
            // every order.
            let sim = self.terminal() == Some(TerminalKind::Simulator);
            match &self.account {
                None => return Err("mode DÉMO : aucun compte connecté — connectez le terminal MT5 du compte de démonstration d'abord".into()),
                Some(a) if a.trade_mode != AccountTradeMode::Demo && !sim => {
                    return Err(format!("mode DÉMO refusé : le compte connecté {} n'est pas un compte de démonstration ({:?})", a.login, a.trade_mode));
                }
                _ => {}
            }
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
        self.log("info", "v1", format!(
            "paramètres V1 enregistrés : mode {}, {} fenêtre {} s, TP {} points, volume {}, {} positions max",
            s.mode.label(), s.symbol, s.window_s, s.tp_points, s.volume, s.max_positions
        ));
        self.cache.dirty = true;
        let mut reply = format!("paramètres V1 enregistrés (mode {})", s.mode.label());
        if s.mode == V1Mode::Demo {
            if let Some(why) = self.v1_execution_block() {
                reply.push_str(&format!(" — aucun ordre ne partira tant que : {why}"));
            }
        }
        Ok(reply)
    }

    /// « Démarrer le mode démo » in one step (phase 6): checks, engine in DEMO AUTO (autonomy
    /// grant bound to the demo account), V1 settings saved with mode DÉMO. On failure the
    /// engine mode is put back as it was.
    pub(crate) async fn cmd_v1_demo_start(&mut self) -> crate::command::Reply {
        if let Some(e) = &self.v1.error {
            return Err(format!("V1 arrêtée : {e} — enregistrez des paramètres valides d'abord"));
        }
        if self.risk.kill_state().active {
            return Err("arrêt d'urgence engagé : réinitialisez-le d'abord (phrase « RESET AEGIS »)".into());
        }
        let sim = self.terminal() == Some(TerminalKind::Simulator);
        let account = match &self.account {
            None => return Err("aucun compte connecté : connectez d'abord le terminal MT5 du compte de démonstration (EA AegisConnector)".into()),
            Some(a) if a.trade_mode != AccountTradeMode::Demo && !sim => {
                return Err(format!("refusé : le compte connecté {} n'est pas un compte de démonstration ({:?})", a.login, a.trade_mode));
            }
            Some(a) => if sim { "le SIMULATEUR".to_string() } else { format!("le compte de démonstration {}", a.login) },
        };
        let s = V1Settings { mode: V1Mode::Demo, ..self.v1.settings.clone() };
        s.validate()?;
        let was = self.mode;
        if was != Mode::DemoAuto {
            self.cmd_set_mode(Mode::DemoAuto, "").await?;
        }
        if let Err(e) = self.cmd_v1_settings(s.clone()).await {
            if was != Mode::DemoAuto {
                let _ = self.cmd_set_mode(was, "").await;
            }
            return Err(e);
        }
        self.audit("user", "v1_demo_start", json!({ "engine_mode_before": was, "symbol": s.symbol, "volume": s.volume, "tp_points": s.tp_points, "max_positions": s.max_positions })).await;
        let mut reply = format!(
            "mode DÉMO V1 démarré sur {account} : moteur en DEMO AUTO, les entrées M1/M2 de {} sont envoyées (volume {}, TP {} points, sans stop-loss individuel, {} positions max)",
            s.symbol, s.volume, s.tp_points, s.max_positions
        );
        if let Some(why) = self.v1_execution_block() {
            reply.push_str(&format!(" — aucun ordre ne partira tant que : {why}"));
        }
        self.log("info", "v1", reply.clone());
        Ok(reply)
    }

    /// « Arrêter la stratégie » (phase 6): the engine goes to MONITOR first (no order can leave
    /// from that moment), then V1 back to BACKTEST. Open positions are kept with their
    /// take-profit: V1 never closes a position.
    pub(crate) async fn cmd_v1_stop(&mut self) -> crate::command::Reply {
        let mut done: Vec<String> = Vec::new();
        if self.mode != Mode::Monitor {
            self.cmd_set_mode(Mode::Monitor, "").await?;
            done.push("moteur en MONITOR (plus aucun ordre)".into());
        }
        if self.v1.error.is_none() && self.v1.settings.mode != V1Mode::Backtest {
            let s = V1Settings { mode: V1Mode::Backtest, ..self.v1.settings.clone() };
            self.cmd_v1_settings(s).await.map_err(|e| format!("moteur en MONITOR (aucun ordre ne part) mais paramètres V1 non enregistrés : {e}"))?;
            done.push("V1 en BACKTEST (observation seulement)".into());
        }
        let open = self.v1_positions();
        let (in_flight, _) = self.v1_in_flight(now_ms());
        let mut reply = if done.is_empty() { "V1 déjà arrêtée (mode BACKTEST, moteur en MONITOR)".to_string() } else { format!("stratégie arrêtée : {}", done.join(", ")) };
        reply.push_str(&format!(
            " ; {} position(s) V1 ouverte(s) conservée(s) avec leur take-profit (V1 ne ferme aucune position)",
            open.len()
        ));
        if in_flight > 0 {
            reply.push_str(&format!(" ; {in_flight} ordre(s) déjà envoyé(s) sans réponse : leur résultat reste suivi"));
        }
        self.audit("user", "v1_stop", json!({ "done": done, "open_positions": open.len(), "in_flight": in_flight })).await;
        self.log("info", "v1", reply.clone());
        self.cache.dirty = true;
        Ok(reply)
    }

    pub(crate) fn v1_view(&self) -> V1View {
        let magic = self.cfg.execution.magic;
        let block = (self.v1.settings.mode == V1Mode::Demo).then(|| self.v1_execution_block()).flatten();
        let in_flight = self
            .executor
            .unsettled_entries()
            .iter()
            .filter(|(c, _)| is_v1(c))
            .map(|(c, _)| c)
            .chain(self.v1.filled.keys())
            .filter(|c| !self.positions.iter().any(|p| &p.comment == *c && p.magic == magic))
            .collect::<HashSet<_>>()
            .len() as u32;
        V1View {
            settings: self.v1.settings.clone(),
            error: self.v1.error.clone(),
            execution: match self.v1.settings.mode {
                V1Mode::Demo => format!(
                    "mode DÉMO : les entrées sont ENVOYÉES au compte de démonstration (ordre au marché, TP, sans stop-loss individuel){}",
                    block.as_ref().map(|b| format!(" — actuellement aucun envoi : {b}")).unwrap_or_default()
                ),
                mode => format!("mode {} : décisions calculées et expliquées, AUCUN ordre envoyé", mode.label()),
            },
            execution_block: block,
            live: self.v1.signal.live(),
            positions: self.v1_positions(),
            in_flight,
            last_entry_ts: self.v1.state.last_entry_ts,
            last_evaluated_m1: self.v1.state.last_evaluated_m1,
            counts: self.v1.counts.clone(),
            decisions: self.v1.decisions.iter().rev().cloned().collect(),
            orders: self.v1.orders.iter().rev().cloned().collect(),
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
