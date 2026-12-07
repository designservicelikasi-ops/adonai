//! AEGIS V1 — automatic data collection from the first connection to MetaTrader 5.
//!
//! As soon as a symbol's specification arrives from the terminal, the engine:
//!
//! 1. asks the terminal for its M1 and M2 candles (`history_req`, done by the engine for every
//!    configured timeframe; M2 needs connector 1.33),
//! 2. asks the tick archive which periods of the last `history_hours` it already holds,
//! 3. requests the missing periods from the terminal (`CopyTicksRange`), ONE range at a time,
//!    each tagged with a request id (`rid`) and closed by `tick_range_end` (connector 1.33),
//! 4. stores each complete answer in the archive (no duplicate: ticks already archived are
//!    skipped) and records the range as confirmed — even with 0 ticks: that is the broker's
//!    answer, not a hole to fill in,
//! 5. keeps collecting live ticks (the normal stream), whether or not a strategy runs.
//!
//! History ticks never reach the live analysis (sequencer, candles in progress, strategies):
//! they are past data. A range whose answer is incomplete (timeout, disconnection, count
//! mismatch, terminal error) is requested again, then reported as failed. Nothing is invented.
//!
//! With a connector older than 1.33 the automatic collection is NOT started (its answers cannot
//! be told apart from gap recovery): the reason is shown, live collection goes on.

use crate::engine::Engine;
use crate::tickflow::LabMsg;
use aegis_protocol::Body;
use aegis_tick::{RichTick, TickQuality, TickSource};
use aegis_ticklab::Coverage;
use aegis_types::{format_ts, now_ms, TerminalKind, TimestampMs};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CollectSection {
    /// Collect the terminal's tick history automatically at each connection.
    pub enabled: bool,
    /// How far back to collect (hours, 1..=168).
    pub history_hours: i64,
    /// Length of one request to the terminal (minutes, 5..=1440).
    pub chunk_minutes: i64,
    /// An answer not finished after this time is requested again (seconds, 10..=600).
    pub request_timeout_s: i64,
    /// Attempts per range before it is reported as failed (1..=10).
    pub max_attempts: u32,
    /// Two covered periods closer than this are one (seconds, 1..=3600): the silence between
    /// two consecutive ticks is not a hole. Coverage is computed per archived batch (every 5 min
    /// or 5 000 ticks), so a short value costs at most one small request per batch boundary.
    pub join_s: i64,
}

impl Default for CollectSection {
    fn default() -> Self {
        CollectSection { enabled: true, history_hours: 24, chunk_minutes: 60, request_timeout_s: 120, max_attempts: 3, join_s: 10 }
    }
}

impl CollectSection {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=168).contains(&self.history_hours) {
            return Err("collect.history_hours must be within 1..168".into());
        }
        if !(5..=1_440).contains(&self.chunk_minutes) {
            return Err("collect.chunk_minutes must be within 5..1440".into());
        }
        if !(10..=600).contains(&self.request_timeout_s) {
            return Err("collect.request_timeout_s must be within 10..600".into());
        }
        if !(1..=10).contains(&self.max_attempts) {
            return Err("collect.max_attempts must be within 1..10".into());
        }
        if !(1..=3_600).contains(&self.join_s) {
            return Err("collect.join_s must be within 1..3600".into());
        }
        Ok(())
    }
}

/// Connector able to answer history requests (`rid` + `tick_range_end`): AegisConnector ≥ 1.33,
/// or the simulator announcing protocol 1.5.
pub fn history_protocol(terminal: TerminalKind, build: &str) -> bool {
    if terminal == TerminalKind::Simulator {
        return build.contains("protocol 1.5");
    }
    let Some(rest) = build.strip_prefix("AegisConnector ") else { return false };
    let ver = rest.split_whitespace().next().unwrap_or("");
    let mut it = ver.split('.').map(|x| x.parse::<u32>().ok());
    match (it.next().flatten(), it.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) >= (1, 33),
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Nothing asked yet (no specification received).
    #[default]
    Idle,
    /// Waiting for the archive to say what it already holds.
    Planning,
    /// Requests in progress.
    Running,
    /// Every missing range was answered (or failed, see `failed`).
    Done,
    /// Not possible here (old connector, archive disabled...): see `reason`.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub from: TimestampMs,
    pub to: TimestampMs,
    pub attempts: u32,
}

#[derive(Debug, Clone)]
pub struct Inflight {
    pub rid: u64,
    pub range: Range,
    pub sent_ms: TimestampMs,
    pub ticks: Vec<RichTick>,
    /// The end frame arrived: the ticks are with the archive writer.
    pub storing: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SymbolCollect {
    pub phase: Phase,
    pub reason: Option<String>,
    pub window: (TimestampMs, TimestampMs),
    pub queue: VecDeque<Range>,
    pub inflight: Option<Inflight>,
    /// Connection the plan was made for (a new connection makes a new plan).
    pub conn: Option<u64>,
    pub planned_ranges: u32,
    pub done_ranges: u32,
    pub empty_ranges: u32,
    /// Holes of the live stream handed to the collector (part of `planned_ranges`).
    pub recovery_ranges: u32,
    pub failed: Vec<(TimestampMs, TimestampMs, String)>,
    pub ticks_received: u64,
    pub ticks_stored: u64,
    pub ticks_already_archived: u64,
    pub ticks_ignored: u64,
    pub started_ms: Option<TimestampMs>,
    pub finished_ms: Option<TimestampMs>,
    pub coverage: Option<Coverage>,
    pub coverage_ms: TimestampMs,
}

/// What to do with the end of an answer.
#[derive(Debug, PartialEq)]
pub enum EndOutcome {
    /// Complete: hand these ticks to the archive.
    Store { from: TimestampMs, to: TimestampMs, ticks: Vec<RichTick> },
    /// Incomplete or refused: requested again later.
    Retry(String),
    /// Too many attempts: reported.
    Failed(String),
    /// Not the request in flight (late answer after a timeout): ignored.
    Unknown,
}

/// Pure state machine (no I/O): the engine feeds it and sends what it returns.
#[derive(Debug, Default)]
pub struct Collector {
    pub symbols: BTreeMap<String, SymbolCollect>,
    next_rid: u64,
}

impl Collector {
    pub fn get(&self, symbol: &str) -> Option<&SymbolCollect> {
        self.symbols.get(symbol)
    }

    pub fn unsupported(&mut self, symbol: &str, conn: u64, reason: &str) {
        let s = self.symbols.entry(symbol.to_string()).or_default();
        s.phase = Phase::Unsupported;
        s.reason = Some(reason.to_string());
        s.conn = Some(conn);
        s.queue.clear();
        s.inflight = None;
    }

    /// A plan is needed for this connection (first spec of the symbol on it).
    pub fn needs_plan(&self, symbol: &str, conn: u64) -> bool {
        self.symbols.get(symbol).is_none_or(|s| s.conn != Some(conn))
    }

    /// Start planning `[from, to]`: the archive is asked what it holds.
    pub fn start_planning(&mut self, symbol: &str, conn: u64, from: TimestampMs, to: TimestampMs, now: TimestampMs) {
        let s = self.symbols.entry(symbol.to_string()).or_default();
        *s = SymbolCollect { coverage: s.coverage.take(), coverage_ms: s.coverage_ms, ..Default::default() };
        s.phase = Phase::Planning;
        s.conn = Some(conn);
        s.window = (from, to);
        s.started_ms = Some(now);
    }

    /// The archive answered: queue the missing ranges, newest first (the most useful for the
    /// strategy and its backtests), each at most `chunk_ms` long.
    pub fn plan(&mut self, symbol: &str, cov: &Coverage, chunk_ms: i64, now: TimestampMs) {
        let Some(s) = self.symbols.get_mut(symbol) else { return };
        s.coverage = Some(cov.clone());
        s.coverage_ms = now;
        if s.phase != Phase::Planning || cov.from != s.window.0 || cov.to != s.window.1 {
            return;
        }
        // Holes of the live stream handed over while planning stay first in the queue.
        let mut q = std::mem::take(&mut s.queue);
        for (a, b) in cov.missing.iter().rev() {
            let mut hi = *b;
            while hi >= *a {
                let lo = (hi - chunk_ms + 1).max(*a);
                q.push_back(Range { from: lo, to: hi, attempts: 0 });
                hi = lo - 1;
            }
        }
        s.planned_ranges = q.len() as u32;
        s.queue = q;
        if s.queue.is_empty() {
            s.phase = Phase::Done;
            s.finished_ms = Some(now);
        } else {
            s.phase = Phase::Running;
        }
    }

    /// A hole seen in the live stream (lost frames, reconnection): requested like history, first
    /// in the queue. Returns false when the collector does not run for this symbol.
    pub fn enqueue_recovery(&mut self, symbol: &str, from: TimestampMs, to: TimestampMs) -> bool {
        let Some(s) = self.symbols.get_mut(symbol) else { return false };
        if matches!(s.phase, Phase::Idle | Phase::Unsupported) || s.conn.is_none() || to < from {
            return false;
        }
        s.queue.push_front(Range { from, to, attempts: 0 });
        s.planned_ranges += 1;
        s.recovery_ranges += 1;
        if s.phase == Phase::Done {
            s.phase = Phase::Running;
            s.finished_ms = None;
        }
        true
    }

    /// The next request to send for `symbol`, if none is in flight.
    pub fn next_request(&mut self, symbol: &str, now: TimestampMs) -> Option<(u64, TimestampMs, TimestampMs)> {
        let s = self.symbols.get_mut(symbol)?;
        if s.phase != Phase::Running || s.inflight.is_some() {
            return None;
        }
        let mut range = s.queue.pop_front()?;
        range.attempts += 1;
        self.next_rid += 1;
        let rid = self.next_rid;
        let (from, to) = (range.from, range.to);
        s.inflight = Some(Inflight { rid, range, sent_ms: now, ticks: Vec::new(), storing: false });
        Some((rid, from, to))
    }

    /// The request could not be sent: back to the queue.
    pub fn unsend(&mut self, symbol: &str) {
        if let Some(s) = self.symbols.get_mut(symbol) {
            if let Some(mut i) = s.inflight.take() {
                i.range.attempts = i.range.attempts.saturating_sub(1);
                s.queue.push_front(i.range);
            }
        }
    }

    /// One history tick. Returns false when it does not belong to the request in flight.
    pub fn on_tick(&mut self, symbol: &str, rid: u64, t: RichTick) -> bool {
        let Some(s) = self.symbols.get_mut(symbol) else { return false };
        match s.inflight.as_mut() {
            Some(i) if i.rid == rid && !i.storing && t.ts_ms >= i.range.from && t.ts_ms <= i.range.to && i.ticks.len() < 5_000_000 => {
                i.ticks.push(t);
                s.ticks_received += 1;
                true
            }
            _ => {
                s.ticks_ignored += 1;
                false
            }
        }
    }

    fn retry_or_fail(s: &mut SymbolCollect, why: String, max_attempts: u32) -> EndOutcome {
        let Some(i) = s.inflight.take() else { return EndOutcome::Unknown };
        if i.range.attempts >= max_attempts {
            s.failed.push((i.range.from, i.range.to, why.clone()));
            Self::finish_if_idle(s);
            EndOutcome::Failed(why)
        } else {
            s.queue.push_back(i.range);
            EndOutcome::Retry(why)
        }
    }

    fn finish_if_idle(s: &mut SymbolCollect) {
        if s.phase == Phase::Running && s.queue.is_empty() && s.inflight.is_none() {
            s.phase = Phase::Done;
            s.finished_ms = Some(now_ms());
        }
    }

    /// End of an answer (`tick_range_end`).
    pub fn on_end(&mut self, symbol: &str, rid: u64, count: u64, error: &str, max_attempts: u32) -> EndOutcome {
        let Some(s) = self.symbols.get_mut(symbol) else { return EndOutcome::Unknown };
        let Some(i) = s.inflight.as_mut().filter(|i| i.rid == rid && !i.storing) else { return EndOutcome::Unknown };
        if !error.is_empty() {
            return Self::retry_or_fail(s, format!("le terminal signale: {error}"), max_attempts);
        }
        if count != i.ticks.len() as u64 {
            let why = format!("{} tick(s) reçu(s) sur {count} annoncé(s)", i.ticks.len());
            return Self::retry_or_fail(s, why, max_attempts);
        }
        i.storing = true;
        EndOutcome::Store { from: i.range.from, to: i.range.to, ticks: std::mem::take(&mut i.ticks) }
    }

    /// The archive stored (or failed to store) the answer of `rid`.
    pub fn on_stored(&mut self, symbol: &str, rid: u64, result: &Result<(u64, u64, u64), String>, max_attempts: u32) {
        let Some(s) = self.symbols.get_mut(symbol) else { return };
        if !s.inflight.as_ref().is_some_and(|i| i.rid == rid) {
            return;
        }
        match result {
            Ok((received, stored, skipped)) => {
                s.inflight = None;
                s.done_ranges += 1;
                if *received == 0 {
                    s.empty_ranges += 1;
                }
                s.ticks_stored += stored;
                s.ticks_already_archived += skipped;
                Self::finish_if_idle(s);
            }
            Err(e) => {
                let _ = Self::retry_or_fail(s, format!("archive: {e}"), max_attempts);
            }
        }
    }

    /// Requests without an answer after `timeout_ms`.
    pub fn check_timeouts(&mut self, now: TimestampMs, timeout_ms: i64, max_attempts: u32) -> Vec<(String, EndOutcome)> {
        let mut out = Vec::new();
        for (sym, s) in self.symbols.iter_mut() {
            if s.inflight.as_ref().is_some_and(|i| !i.storing && now - i.sent_ms > timeout_ms) {
                let n = s.inflight.as_ref().map(|i| i.ticks.len()).unwrap_or(0);
                out.push((sym.clone(), Self::retry_or_fail(s, format!("pas de fin de réponse après {} s ({n} tick(s) reçus)", timeout_ms / 1_000), max_attempts)));
            }
        }
        out
    }

    /// The terminal disconnected: the answer in flight is incomplete; requested again by the
    /// plan of the next connection (which re-reads the archive).
    pub fn on_disconnect(&mut self) {
        for s in self.symbols.values_mut() {
            if s.inflight.as_ref().is_some_and(|i| !i.storing) {
                s.inflight = None;
            }
            s.conn = None;
            if matches!(s.phase, Phase::Running | Phase::Planning) {
                s.reason = Some("terminal déconnecté: la collecte reprendra à la reconnexion".into());
            }
        }
    }
}

/// Shown by the API and the desktop.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CollectView {
    pub enabled: bool,
    pub history_hours: i64,
    pub symbols: Vec<SymbolCollectView>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SymbolCollectView {
    pub symbol: String,
    pub phase: Phase,
    pub reason: Option<String>,
    pub window_from: TimestampMs,
    pub window_to: TimestampMs,
    pub planned_ranges: u32,
    pub done_ranges: u32,
    pub empty_ranges: u32,
    pub recovery_ranges: u32,
    pub queued_ranges: u32,
    pub in_flight: Option<(TimestampMs, TimestampMs, usize)>,
    pub failed: Vec<(TimestampMs, TimestampMs, String)>,
    pub ticks_received: u64,
    pub ticks_stored: u64,
    pub ticks_already_archived: u64,
    pub ticks_ignored: u64,
    pub started_ms: Option<TimestampMs>,
    pub finished_ms: Option<TimestampMs>,
    /// What the archive holds over the last `history_hours` (refreshed every minute).
    pub coverage: Option<Coverage>,
    /// M1 / M2 candles stored by the engine (closed bars: count, first, last, missing minutes).
    pub candles: Vec<CandleCoverage>,
}

/// Closed candles of one timeframe in memory: how many, and how many slots are missing
/// between the first and the last (week-ends and market closures included: they are listed,
/// not judged).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CandleCoverage {
    pub timeframe: String,
    pub count: usize,
    pub first_ts: Option<TimestampMs>,
    pub last_ts: Option<TimestampMs>,
    pub missing_slots: u64,
    pub duplicates: u64,
    /// The 5 largest holes `(from, to, slots)`.
    pub largest_holes: Vec<(TimestampMs, TimestampMs, u64)>,
}

/// Holes and duplicates in a series of candle open times.
pub fn candle_coverage(timeframe: &str, slot_ms: i64, opens: &[TimestampMs]) -> CandleCoverage {
    let mut v = opens.to_vec();
    v.sort_unstable();
    let n = v.len();
    v.dedup();
    let duplicates = (n - v.len()) as u64;
    let mut holes: Vec<(TimestampMs, TimestampMs, u64)> = v
        .windows(2)
        .filter(|w| w[1] - w[0] > slot_ms)
        .map(|w| (w[0] + slot_ms, w[1] - 1, ((w[1] - w[0]) / slot_ms - 1) as u64))
        .collect();
    let missing_slots = holes.iter().map(|h| h.2).sum();
    holes.sort_by_key(|h| std::cmp::Reverse(h.2));
    holes.truncate(5);
    CandleCoverage { timeframe: timeframe.into(), count: v.len(), first_ts: v.first().copied(), last_ts: v.last().copied(), missing_slots, duplicates, largest_holes: holes }
}

// ------------------------------------------------------------------- engine glue

impl Engine {
    fn collect_cfg(&self) -> &CollectSection {
        &self.cfg.collect
    }

    /// A symbol's specification arrived: start the history collection for this connection.
    pub(crate) fn collect_on_spec(&mut self, symbol: &str) {
        let Some((conn, terminal, build)) = self.conn.as_ref().map(|c| (c.id, c.info.terminal, c.info.build.clone())) else { return };
        if !self.collector.needs_plan(symbol, conn) {
            return;
        }
        if !self.collect_cfg().enabled {
            self.collector.unsupported(symbol, conn, "collecte de l'historique désactivée (collect.enabled = false)");
            return;
        }
        if self.tick.lab.is_none() {
            self.collector.unsupported(symbol, conn, "archive des ticks désactivée ou indisponible: rien où enregistrer l'historique");
            return;
        }
        if !history_protocol(terminal, &build) {
            self.collector.unsupported(symbol, conn, &format!("connecteur « {build} »: la collecte automatique de l'historique demande AegisConnector 1.33 ou plus récent (collecte en direct active)"));
            self.log("warn", "collect", format!("{symbol}: collecte de l'historique non lancée: connecteur antérieur à 1.33"));
            return;
        }
        let now = now_ms();
        let hours = self.collect_cfg().history_hours;
        self.collect_start(symbol, conn, now - hours * 3_600_000, now - 1, now);
    }

    fn collect_start(&mut self, symbol: &str, conn: u64, from: TimestampMs, to: TimestampMs, now: TimestampMs) {
        let join = self.collect_cfg().join_s * 1_000;
        self.collector.start_planning(symbol, conn, from, to, now);
        let sent = self.tick.lab.as_ref().is_some_and(|lab| lab.tx.try_send(LabMsg::Coverage { symbol: symbol.to_string(), from, to, join_ms: join }).is_ok());
        if sent {
            self.log("info", "collect", format!("{symbol}: collecte de l'historique {} → {} (recherche des périodes manquantes)", format_ts(from), format_ts(to)));
        } else {
            self.collector.unsupported(symbol, conn, "archive occupée: collecte non planifiée, réessayez");
        }
    }

    /// A hole of the live stream: handed to the collector when it runs (connector 1.33).
    pub(crate) fn collect_recovery(&mut self, symbol: &str, from: TimestampMs, to: TimestampMs) -> bool {
        self.conn.is_some() && self.collector.enqueue_recovery(symbol, from, to)
    }

    /// Manual request (API / desktop): collect the last `hours` again for `symbol`.
    pub(crate) fn cmd_collect_history(&mut self, symbol: &str, hours: i64) -> crate::command::Reply {
        if !(1..=168).contains(&hours) {
            return Err("durée hors limites (1 à 168 h)".into());
        }
        let Some((conn, terminal, build)) = self.conn.as_ref().map(|c| (c.id, c.info.terminal, c.info.build.clone())) else {
            return Err("terminal déconnecté".into());
        };
        if !self.specs.contains_key(symbol) {
            return Err(format!("{symbol}: instrument inconnu du terminal connecté"));
        }
        if self.tick.lab.is_none() {
            return Err("archive des ticks désactivée ou indisponible".into());
        }
        if !history_protocol(terminal, &build) {
            return Err(format!("connecteur « {build} »: AegisConnector 1.33 ou plus récent requis pour la collecte de l'historique"));
        }
        if self.collector.get(symbol).is_some_and(|s| matches!(s.phase, Phase::Planning | Phase::Running)) {
            return Err(format!("{symbol}: collecte déjà en cours"));
        }
        let now = now_ms();
        self.collect_start(symbol, conn, now - hours * 3_600_000, now - 1, now);
        Ok(format!("{symbol}: collecte des {hours} dernière(s) heure(s) lancée; seules les périodes absentes de l'archive sont demandées"))
    }

    /// A history tick (`rid` > 0): validated, kept for its range; never analysed live.
    pub(crate) fn collect_on_tick(&mut self, symbol: &str, rid: u64, t: RichTick) {
        let ok = t.bid.is_finite() && t.ask.is_finite() && t.bid > 0.0 && t.ask >= t.bid && t.ts_ms > 0;
        if !ok || !self.collector.on_tick(symbol, rid, t) {
            self.tick.totals.history_ignored += 1;
        }
    }

    pub(crate) fn collect_on_end(&mut self, symbol: &str, rid: u64, count: u64, error: &str) {
        let max = self.collect_cfg().max_attempts;
        match self.collector.on_end(symbol, rid, count, error, max) {
            EndOutcome::Store { from, to, ticks } => {
                let point = self.specs.get(symbol).map(|s| s.point).unwrap_or(0.0);
                let msg = LabMsg::History { symbol: symbol.to_string(), point, rid, from, to, ticks };
                let sent = self.tick.lab.as_ref().is_some_and(|lab| lab.tx.try_send(msg).is_ok());
                if !sent {
                    self.collector.on_stored(symbol, rid, &Err("archive occupée".into()), max);
                }
            }
            EndOutcome::Retry(why) => self.log("warn", "collect", format!("{symbol}: réponse incomplète ({why}): plage redemandée")),
            EndOutcome::Failed(why) => self.log("error", "collect", format!("{symbol}: plage abandonnée après {max} essai(s): {why}")),
            EndOutcome::Unknown => {}
        }
    }

    pub(crate) fn collect_on_stored(&mut self, symbol: &str, rid: u64, from: TimestampMs, to: TimestampMs, result: Result<(u64, u64, u64), String>) {
        let max = self.collect_cfg().max_attempts;
        match &result {
            Ok((received, stored, skipped)) => self.log(
                "info",
                "collect",
                format!("{symbol}: {} → {}: {received} tick(s) fourni(s) par le terminal, {stored} archivé(s), {skipped} déjà présent(s)", format_ts(from), format_ts(to)),
            ),
            Err(e) => self.log("error", "collect", format!("{symbol}: historique {} → {} non archivé: {e}", format_ts(from), format_ts(to))),
        }
        let was_running = self.collector.get(symbol).is_some_and(|s| s.phase == Phase::Running);
        self.collector.on_stored(symbol, rid, &result, max);
        if let Some(s) = self.collector.get(symbol) {
            if was_running && s.phase == Phase::Done {
                let (done, empty, failed, stored) = (s.done_ranges, s.empty_ranges, s.failed.len(), s.ticks_stored);
                self.log("info", "collect", format!("{symbol}: collecte de l'historique terminée: {done} plage(s) reçue(s) dont {empty} vide(s), {failed} en échec, {stored} tick(s) ajouté(s)"));
                self.collect_refresh_coverage(symbol);
            }
        }
    }

    pub(crate) fn collect_on_coverage(&mut self, cov: Coverage) {
        let chunk = self.collect_cfg().chunk_minutes * 60_000;
        let symbol = cov.symbol.clone();
        self.collector.plan(&symbol, &cov, chunk, now_ms());
        let Some(s) = self.collector.get(&symbol) else { return };
        let nothing_missing = s.phase == Phase::Done && s.planned_ranges == 0 && s.finished_ms.is_some_and(|f| f == s.coverage_ms);
        let just_planned = s.phase == Phase::Running && s.done_ranges == 0 && s.inflight.is_none() && s.queue.len() as u32 == s.planned_ranges;
        let planned = s.planned_ranges;
        if nothing_missing {
            self.log("info", "collect", format!("{symbol}: aucune période manquante dans l'archive sur la fenêtre ({} tick(s) archivés, {} doublon(s))", cov.batch_ticks, cov.duplicates));
        }
        if just_planned {
            let missing_min = cov.missing_ms / 60_000;
            self.log("info", "collect", format!("{symbol}: {} période(s) manquante(s) ({missing_min} min) → {planned} demande(s) au terminal", cov.missing.len()));
        }
    }

    fn collect_refresh_coverage(&mut self, symbol: &str) {
        let hours = self.collect_cfg().history_hours;
        let join = self.collect_cfg().join_s * 1_000;
        let now = now_ms();
        if let Some(lab) = &self.tick.lab {
            let _ = lab.tx.try_send(LabMsg::Coverage { symbol: symbol.to_string(), from: now - hours * 3_600_000, to: now, join_ms: join });
        }
    }

    /// Every 250 ms: timeouts, next request, coverage refresh (every minute).
    pub(crate) fn collect_timer(&mut self, now: TimestampMs) {
        let timeout = self.collect_cfg().request_timeout_s * 1_000;
        let max = self.collect_cfg().max_attempts;
        for (sym, out) in self.collector.check_timeouts(now, timeout, max) {
            match out {
                EndOutcome::Retry(why) => self.log("warn", "collect", format!("{sym}: {why}: plage redemandée")),
                EndOutcome::Failed(why) => self.log("error", "collect", format!("{sym}: plage abandonnée après {max} essai(s): {why}")),
                _ => {}
            }
        }
        if self.conn.is_none() {
            return;
        }
        let symbols: Vec<String> = self.collector.symbols.keys().cloned().collect();
        for sym in symbols {
            if let Some((rid, from, to)) = self.collector.next_request(&sym, now) {
                if self.send_raw_pub(Body::TickReq { symbol: sym.clone(), from, to, rid }).is_err() {
                    self.collector.unsend(&sym);
                }
            }
            let stale = self.collector.get(&sym).is_some_and(|s| s.phase != Phase::Planning && now - s.coverage_ms >= 60_000);
            if stale {
                if let Some(s) = self.collector.symbols.get_mut(&sym) {
                    s.coverage_ms = now;
                }
                self.collect_refresh_coverage(&sym);
            }
        }
    }

    pub(crate) fn collect_view(&self) -> CollectView {
        let symbols = self
            .collector
            .symbols
            .iter()
            .map(|(sym, s)| {
                let candles = [aegis_types::Timeframe::M1, aegis_types::Timeframe::M2]
                    .into_iter()
                    .map(|tf| {
                        let opens: Vec<TimestampMs> = self.market.candles(sym, tf).iter().map(|c| c.open_ts).collect();
                        candle_coverage(tf.as_str(), tf.millis(), &opens)
                    })
                    .collect();
                SymbolCollectView {
                    symbol: sym.clone(),
                    phase: s.phase,
                    reason: s.reason.clone(),
                    window_from: s.window.0,
                    window_to: s.window.1,
                    planned_ranges: s.planned_ranges,
                    done_ranges: s.done_ranges,
                    empty_ranges: s.empty_ranges,
                    recovery_ranges: s.recovery_ranges,
                    queued_ranges: s.queue.len() as u32,
                    in_flight: s.inflight.as_ref().map(|i| (i.range.from, i.range.to, i.ticks.len())),
                    failed: s.failed.clone(),
                    ticks_received: s.ticks_received,
                    ticks_stored: s.ticks_stored,
                    ticks_already_archived: s.ticks_already_archived,
                    ticks_ignored: s.ticks_ignored,
                    started_ms: s.started_ms,
                    finished_ms: s.finished_ms,
                    coverage: s.coverage.clone(),
                    candles,
                }
            })
            .collect();
        CollectView { enabled: self.cfg.collect.enabled, history_hours: self.cfg.collect.history_hours, symbols }
    }
}

/// Build the archive tick for a history frame.
pub fn history_tick(time: TimestampMs, recv: TimestampMs, bid: f64, ask: f64, last: f64, vol: f64, flags: u32) -> RichTick {
    RichTick { ts_ms: time, recv_ms: recv, bid, ask, last, volume: vol, flags, seq: 0, source: TickSource::Recovered, quality: TickQuality::Ok }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cov(symbol: &str, from: i64, to: i64, missing: Vec<(i64, i64)>) -> Coverage {
        Coverage { symbol: symbol.into(), from, to, missing, ..Default::default() }
    }

    fn tick(ts: i64) -> RichTick {
        history_tick(ts, ts + 5, 1.1, 1.1001, 0.0, 0.0, 6)
    }

    #[test]
    fn connector_version_gate() {
        assert!(history_protocol(TerminalKind::Mt5, "AegisConnector 1.33 / MT5 build 6368"));
        assert!(history_protocol(TerminalKind::Mt5, "AegisConnector 2.0 / MT5 build 7000"));
        assert!(!history_protocol(TerminalKind::Mt5, "AegisConnector 1.32 / MT5 build 6368"));
        assert!(!history_protocol(TerminalKind::Mt5, "AegisConnector 1.4 / MT5"));
        assert!(!history_protocol(TerminalKind::Mt5, "something else"));
        assert!(history_protocol(TerminalKind::Simulator, "aegis-simterminal (protocol 1.5)"));
        assert!(!history_protocol(TerminalKind::Simulator, "aegis-simterminal (protocol 1.4)"));
    }

    #[test]
    fn plan_splits_missing_periods_newest_first_and_goes_one_at_a_time() {
        let mut c = Collector::default();
        let h = 3_600_000;
        c.start_planning("EURUSD", 1, 0, 10 * h, 0);
        assert_eq!(c.next_request("EURUSD", 0), None, "nothing before the plan");
        // Missing: [0, 2.5h) and [9h, 10h].
        c.plan("EURUSD", &cov("EURUSD", 0, 10 * h, vec![(0, 5 * h / 2 - 1), (9 * h, 10 * h)]), h, 1);
        let s = c.get("EURUSD").unwrap();
        assert_eq!(s.phase, Phase::Running);
        let q: Vec<(i64, i64)> = s.queue.iter().map(|r| (r.from, r.to)).collect();
        assert_eq!(q, vec![(9 * h + 1, 10 * h), (9 * h, 9 * h), (3 * h / 2, 5 * h / 2 - 1), (h / 2, 3 * h / 2 - 1), (0, h / 2 - 1)]);
        let (rid, from, to) = c.next_request("EURUSD", 10).unwrap();
        assert_eq!((from, to), (9 * h + 1, 10 * h));
        assert_eq!(c.next_request("EURUSD", 11), None, "one request in flight at a time");
        // A tick of another request or outside the range is ignored.
        assert!(!c.on_tick("EURUSD", rid + 1, tick(9 * h + 5)));
        assert!(!c.on_tick("EURUSD", rid, tick(5)));
        assert!(c.on_tick("EURUSD", rid, tick(9 * h + 5)));
        assert!(c.on_tick("EURUSD", rid, tick(9 * h + 9)));
        match c.on_end("EURUSD", rid, 2, "", 3) {
            EndOutcome::Store { from: f, to: t, ticks } => assert_eq!((f, t, ticks.len()), (9 * h + 1, 10 * h, 2)),
            o => panic!("{o:?}"),
        }
        assert_eq!(c.next_request("EURUSD", 12), None, "still storing");
        c.on_stored("EURUSD", rid, &Ok((2, 2, 0)), 3);
        assert_eq!(c.get("EURUSD").unwrap().done_ranges, 1);
        assert!(c.next_request("EURUSD", 13).is_some());
    }

    #[test]
    fn nothing_missing_means_done_and_a_stale_plan_is_ignored() {
        let mut c = Collector::default();
        c.start_planning("EURUSD", 1, 0, 1_000, 0);
        c.plan("EURUSD", &cov("EURUSD", 0, 999, vec![(0, 10)]), 100, 1);
        assert_eq!(c.get("EURUSD").unwrap().phase, Phase::Planning, "coverage of another window");
        c.plan("EURUSD", &cov("EURUSD", 0, 1_000, vec![]), 100, 1);
        assert_eq!(c.get("EURUSD").unwrap().phase, Phase::Done);
        assert!(!c.needs_plan("EURUSD", 1));
        assert!(c.needs_plan("EURUSD", 2), "a new connection makes a new plan");
    }

    #[test]
    fn incomplete_answers_are_retried_then_reported() {
        let mut c = Collector::default();
        c.start_planning("EURUSD", 1, 0, 1_000, 0);
        c.plan("EURUSD", &cov("EURUSD", 0, 1_000, vec![(0, 1_000)]), 10_000, 0);
        // 1: count mismatch (a tick lost) -> retry
        let (rid, ..) = c.next_request("EURUSD", 0).unwrap();
        c.on_tick("EURUSD", rid, tick(10));
        assert!(matches!(c.on_end("EURUSD", rid, 2, "", 3), EndOutcome::Retry(w) if w.contains("1 tick(s) reçu(s) sur 2")));
        // 2: terminal error -> retry
        let (rid, ..) = c.next_request("EURUSD", 1).unwrap();
        assert!(matches!(c.on_end("EURUSD", rid, 0, "CopyTicksRange failed, error 4401", 3), EndOutcome::Retry(_)));
        // 3: timeout -> third attempt failed
        let (rid, ..) = c.next_request("EURUSD", 2).unwrap();
        let out = c.check_timeouts(200_000, 120_000, 3);
        assert!(matches!(&out[0].1, EndOutcome::Failed(w) if w.contains("pas de fin de réponse")));
        assert_eq!(c.on_end("EURUSD", rid, 0, "", 3), EndOutcome::Unknown, "a late end after the timeout is ignored");
        let s = c.get("EURUSD").unwrap();
        assert_eq!(s.failed.len(), 1);
        assert_eq!(s.phase, Phase::Done);
    }

    #[test]
    fn empty_answer_is_a_confirmed_range_and_disconnection_drops_the_partial_answer() {
        let mut c = Collector::default();
        c.start_planning("EURUSD", 1, 0, 1_000, 0);
        c.plan("EURUSD", &cov("EURUSD", 0, 1_000, vec![(0, 1_000)]), 500, 0);
        let (rid, ..) = c.next_request("EURUSD", 0).unwrap();
        assert!(matches!(c.on_end("EURUSD", rid, 0, "", 3), EndOutcome::Store { ticks, .. } if ticks.is_empty()));
        c.on_stored("EURUSD", rid, &Ok((0, 0, 0)), 3);
        assert_eq!(c.get("EURUSD").unwrap().empty_ranges, 1);
        let (rid, ..) = c.next_request("EURUSD", 1).unwrap();
        c.on_tick("EURUSD", rid, tick(3));
        c.on_disconnect();
        let s = c.get("EURUSD").unwrap();
        assert!(s.inflight.is_none() && s.reason.as_deref().unwrap().contains("déconnecté"));
        assert!(c.needs_plan("EURUSD", 2));
    }

    #[test]
    fn live_holes_are_handed_to_the_collector_only_while_it_runs() {
        let mut c = Collector::default();
        assert!(!c.enqueue_recovery("EURUSD", 0, 10), "unknown symbol");
        c.unsupported("EURUSD", 1, "old connector");
        assert!(!c.enqueue_recovery("EURUSD", 0, 10), "old connector: the 3.0 recovery is used");
        c.start_planning("EURUSD", 2, 0, 1_000, 0);
        c.plan("EURUSD", &cov("EURUSD", 0, 1_000, vec![]), 500, 0);
        assert_eq!(c.get("EURUSD").unwrap().phase, Phase::Done);
        assert!(c.enqueue_recovery("EURUSD", 2_000, 3_000));
        let s = c.get("EURUSD").unwrap();
        assert_eq!((s.phase, s.recovery_ranges, s.planned_ranges), (Phase::Running, 1, 1));
        assert_eq!(c.next_request("EURUSD", 1).map(|r| (r.1, r.2)), Some((2_000, 3_000)));
        // A hole handed over while the plan is being made is kept, before the planned ranges.
        c.start_planning("EURUSD", 3, 0, 10_000, 2);
        assert!(c.enqueue_recovery("EURUSD", 9_000, 9_500));
        c.plan("EURUSD", &cov("EURUSD", 0, 10_000, vec![(0, 999)]), 5_000, 3);
        let q: Vec<(i64, i64)> = c.get("EURUSD").unwrap().queue.iter().map(|r| (r.from, r.to)).collect();
        assert_eq!(q, vec![(9_000, 9_500), (0, 999)]);
        assert_eq!(c.get("EURUSD").unwrap().planned_ranges, 2);
        c.on_disconnect();
        assert!(!c.enqueue_recovery("EURUSD", 4_000, 5_000), "no connection: replanned at the next one");
    }

    #[test]
    fn candle_holes_and_duplicates_are_counted_not_filled() {
        let m = 60_000;
        let c = candle_coverage("M1", m, &[0, m, m, 2 * m, 6 * m, 7 * m, 20 * m]);
        assert_eq!(c.count, 6);
        assert_eq!(c.duplicates, 1);
        assert_eq!(c.missing_slots, 3 + 12);
        assert_eq!(c.largest_holes[0], (8 * m, 20 * m - 1, 12));
        assert_eq!(c.largest_holes[1], (3 * m, 6 * m - 1, 3));
        let e = candle_coverage("M2", 2 * m, &[]);
        assert_eq!((e.count, e.missing_slots), (0, 0));
    }

    #[test]
    fn config_is_validated() {
        assert!(CollectSection::default().validate().is_ok());
        assert!(CollectSection { history_hours: 0, ..Default::default() }.validate().is_err());
        assert!(CollectSection { history_hours: 169, ..Default::default() }.validate().is_err());
        assert!(CollectSection { chunk_minutes: 2, ..Default::default() }.validate().is_err());
        assert!(CollectSection { max_attempts: 0, ..Default::default() }.validate().is_err());
    }
}
