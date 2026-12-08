//! AEGIS 3.0 tick-first pipeline inside the engine.
//!
//! ```text
//! tick frame → sequencer → (accepted) windows, candles, archive → features
//!            → exit intelligence on tick-strategy positions
//!            → strategies + fusion (with candle context, news, costs) → BUY / SELL / WAIT
//!            → BUY/SELL: the common entry pipeline (checks, probability, risk, persistence, order)
//! closed tick position → experience → Fast Learning (champion / challengers)
//! ```
//! Nothing waits for a candle to close. Learning runs on the event loop but only does
//! incremental updates (microseconds); heavy work (backtests, archive I/O) runs elsewhere.

use crate::decide::{EntrySource, TickEntry};
use crate::engine::Engine;
use aegis_tick::exit::{ExitConfig, ExitDecision, PositionState};
use aegis_tick::features::{FeatureConfig, TickFeatures, TickWindows};
use aegis_tick::fusion::{self, Decision, DecisionAction, FusionConfig, MarketContext};
use aegis_tick::learn::{Experience, LearnConfig, LearnEvent, LearnStats, Registry};
use aegis_tick::sequencer::{SeqOutcome, SequencerConfig, SequencerStats, TickSequencer};
use aegis_tick::strategies::{build_tick_strategy, default_tick_strategies, TickStrategy};
use aegis_tick::{RichTick, TickSource};
use aegis_ticklab::{BatchMeta, Batcher, LabConfig, LabStats, TickLab, VerifyReport};
use aegis_strategy::{SignalIntent, StrategyStage};
use aegis_types::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, VecDeque};

// ------------------------------------------------------------------ configuration

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SlMode {
    /// Classic stop placed at the broker.
    #[default]
    Broker,
    /// Tight stop managed by the exit intelligence; the broker keeps a wider emergency stop.
    Virtual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TickSection {
    /// Tick-first analysis (sequencing, features, decisions, archive). Default on.
    pub enabled: bool,
    /// Tick strategies may propose entries (still subject to stage, mode, autonomy, risk).
    pub trading: bool,
    pub sequencer: SequencerConfig,
    pub features: FeatureConfig,
    pub fusion: FusionConfig,
    pub exit: ExitConfig,
    pub learn: LearnConfig,
    pub sl_mode: SlMode,
    /// Virtual mode: the broker stop is placed at this multiple of the tight stop (≥ 1.5).
    pub emergency_sl_multiple: f64,
    /// At most one entry proposal per symbol to the risk pipeline per this many ms.
    pub entry_min_interval_ms: i64,
    /// Exit intelligence evaluation period per position (ms).
    pub exit_interval_ms: i64,
    /// Open tick-strategy positions allowed per symbol.
    pub max_positions_per_symbol: usize,
}

impl Default for TickSection {
    fn default() -> Self {
        TickSection {
            enabled: true,
            trading: true,
            sequencer: SequencerConfig::default(),
            features: FeatureConfig::default(),
            fusion: FusionConfig::default(),
            exit: ExitConfig::default(),
            learn: LearnConfig::default(),
            sl_mode: SlMode::Broker,
            emergency_sl_multiple: 2.5,
            entry_min_interval_ms: 5_000,
            exit_interval_ms: 100,
            max_positions_per_symbol: 1,
        }
    }
}

impl TickSection {
    pub fn validate(&self) -> Result<(), String> {
        self.sequencer.validate()?;
        self.features.validate()?;
        self.fusion.validate()?;
        self.exit.validate()?;
        self.learn.validate()?;
        if !(self.emergency_sl_multiple.is_finite() && (1.5..=20.0).contains(&self.emergency_sl_multiple)) {
            return Err("tick.emergency_sl_multiple must be within 1.5..20".into());
        }
        if !(0..=3_600_000).contains(&self.entry_min_interval_ms) || !(10..=60_000).contains(&self.exit_interval_ms) {
            return Err("tick.entry_min_interval_ms / exit_interval_ms out of range".into());
        }
        if !(1..=10).contains(&self.max_positions_per_symbol) {
            return Err("tick.max_positions_per_symbol must be within 1..10".into());
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ state

pub(crate) struct SymbolTicks {
    pub seq: TickSequencer,
    pub win: TickWindows,
    pub features: Option<TickFeatures>,
    pub context: MarketContext,
    pub context_ms: TimestampMs,
    pub context_dirty: bool,
    pub last_entry_ms: TimestampMs,
    pub last_decision: Option<Decision>,
    pub decisions: VecDeque<Decision>,
    pub recent: VecDeque<(TimestampMs, f64, f64)>,
    pub last_recv_ms: TimestampMs,
    pub waits: u64,
    pub buys: u64,
    pub sells: u64,
}

pub(crate) struct TickSlot {
    pub strategy: Box<dyn TickStrategy>,
    pub stage: StrategyStage,
    pub enabled: bool,
    pub signals: u64,
}

/// What we remember about a tick-strategy order / position until it is learned from.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TickMeta {
    pub decision_id: String,
    pub strategy_id: String,
    pub symbol: String,
    pub side: Side,
    pub features: Vec<f64>,
    pub context_alignment: f64,
    pub news_state: String,
    pub expected_net_points: f64,
    pub cost_points: f64,
    /// Manual launch that opened the position (Strategy Studio).
    #[serde(default)]
    pub launch_id: Option<String>,
    /// Strategy V6 had chosen when it opened the position.
    #[serde(default)]
    pub sub_strategy: Option<String>,
    pub entry_spread_points: f64,
    pub virtual_sl_points: f64,
    pub point: f64,
    pub opened_ms: TimestampMs,
    pub entry: f64,
    pub mfe_points: f64,
    pub mae_points: f64,
    pub net: f64,
    pub gross: f64,
    pub costs: f64,
    pub partial_done: bool,
    pub last_exit_eval_ms: TimestampMs,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TickTotals {
    pub frames: u64,
    pub accepted: u64,
    pub evaluations: u64,
    pub eval_us_mean: f64,
    pub eval_us_max: f64,
    pub proposals: u64,
    pub entries_sent: u64,
    pub exits_sent: u64,
    pub experiences: u64,
    /// History ticks (AEGIS V1 collection) that matched no request in flight, or invalid.
    #[serde(default)]
    pub history_ignored: u64,
}

pub(crate) enum LabMsg {
    Tick(String, f64, RichTick),
    /// AEGIS V1: complete answer of the terminal for `[from, to]` (history collection).
    History { symbol: String, point: f64, rid: u64, from: TimestampMs, to: TimestampMs, ticks: Vec<RichTick> },
    /// AEGIS V1: what the archive holds for `symbol` over `[from, to]`.
    Coverage { symbol: String, from: TimestampMs, to: TimestampMs, join_ms: i64 },
    Flush,
    Verify,
    Retention(i64),
}

pub(crate) enum LabEvent {
    Written(BatchMeta),
    /// Live ticks not written because the archive already held them (symbol, count).
    AlreadyArchived(String, u64),
    /// `(ticks received, ticks archived, ticks already archived)` or the error.
    HistoryStored { symbol: String, rid: u64, from: TimestampMs, to: TimestampMs, result: Result<(u64, u64, u64), String> },
    Coverage(aegis_ticklab::Coverage),
    Failed(String),
    Stats(LabStats, usize),
    Verified(VerifyReport),
    Retention(u64, Vec<String>),
}

pub(crate) struct LabHandle {
    pub tx: std::sync::mpsc::SyncSender<LabMsg>,
    pub rx: std::sync::Mutex<std::sync::mpsc::Receiver<LabEvent>>,
    pub root: std::path::PathBuf,
}

/// Write every tick waiting in the batcher (kept in memory again if the write fails).
fn flush_pending(lab: &mut TickLab, batcher: &mut Batcher, tx_out: &std::sync::mpsc::Sender<LabEvent>, now: TimestampMs) {
    for (sym, point, ticks) in batcher.due(now, true) {
        match lab.write_new(&sym, point, &ticks, now) {
            Ok((m, skipped)) => {
                if skipped > 0 {
                    let _ = tx_out.send(LabEvent::AlreadyArchived(sym.clone(), skipped));
                }
                if let Some(m) = m {
                    let _ = tx_out.send(LabEvent::Written(m));
                }
            }
            Err(e) => {
                let _ = tx_out.send(LabEvent::Failed(e.to_string()));
                batcher.restore(&sym, point, ticks, now);
            }
        }
    }
}

/// Dedicated writer thread: batching, compression, read-back verification.
fn spawn_lab(root: std::path::PathBuf, cfg: LabConfig) -> Result<LabHandle, String> {
    let mut lab = TickLab::open(&root).map_err(|e| e.to_string())?;
    let (tx, rx_in) = std::sync::mpsc::sync_channel::<LabMsg>(200_000);
    let (tx_out, rx) = std::sync::mpsc::channel::<LabEvent>();
    let _ = tx_out.send(LabEvent::Stats(lab.stats(), 0));
    std::thread::Builder::new()
        .name("aegis-ticklab".into())
        .spawn(move || {
            let mut batcher = Batcher::new(cfg);
            let mut failures_in_row = 0u32;
            let mut stats_sent = std::time::Instant::now();
            loop {
                let msg = rx_in.recv_timeout(std::time::Duration::from_millis(1_000));
                let now = now_ms();
                let mut flush_all = false;
                let timed_out = matches!(msg, Err(std::sync::mpsc::RecvTimeoutError::Timeout));
                let disconnected = matches!(msg, Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
                match msg {
                    Ok(LabMsg::Tick(sym, point, t)) => batcher.push(&sym, point, t, now),
                    Ok(LabMsg::History { symbol, point, rid, from, to, ticks }) => {
                        // Live ticks still in memory are written first: the history is then
                        // compared with everything archived, so nothing is stored twice.
                        flush_pending(&mut lab, &mut batcher, &tx_out, now);
                        let received = ticks.len() as u64;
                        let result = match lab.store_history(&symbol, point, from, to, &ticks, batcher.cfg.batch_ticks, now) {
                            Ok((written, skipped)) => {
                                let stored = written.iter().map(|m| m.count).sum::<u64>();
                                for m in written {
                                    let _ = tx_out.send(LabEvent::Written(m));
                                }
                                Ok((received, stored, skipped))
                            }
                            Err(e) => Err(e.to_string()),
                        };
                        let _ = tx_out.send(LabEvent::HistoryStored { symbol, rid, from, to, result });
                    }
                    Ok(LabMsg::Coverage { symbol, from, to, join_ms }) => {
                        flush_pending(&mut lab, &mut batcher, &tx_out, now);
                        let _ = tx_out.send(LabEvent::Coverage(lab.coverage(&symbol, from, to, join_ms)));
                    }
                    Ok(LabMsg::Flush) => flush_all = true,
                    Ok(LabMsg::Verify) => {
                        let r = lab.verify_all(now);
                        let _ = tx_out.send(LabEvent::Verified(r));
                    }
                    Ok(LabMsg::Retention(days)) => {
                        let (n, p) = lab.apply_retention(days, now);
                        let _ = tx_out.send(LabEvent::Retention(n, p));
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => flush_all = true,
                }
                let due = batcher.due(now, flush_all);
                let wrote = !due.is_empty();
                for (sym, point, ticks) in due {
                    match lab.write_new(&sym, point, &ticks, now) {
                        Ok((m, skipped)) => {
                            failures_in_row = 0;
                            if skipped > 0 {
                                let _ = tx_out.send(LabEvent::AlreadyArchived(sym.clone(), skipped));
                            }
                            if let Some(m) = m {
                                let _ = tx_out.send(LabEvent::Written(m));
                            }
                        }
                        Err(e) => {
                            failures_in_row += 1;
                            let _ = tx_out.send(LabEvent::Failed(e.to_string()));
                            // Keep the raw ticks (bounded) until a write succeeds.
                            if batcher.pending() < 2_000_000 {
                                batcher.restore(&sym, point, ticks, now);
                            }
                        }
                    }
                }
                // Report at least every 2 s, whatever the tick rate.
                if wrote || timed_out || flush_all || stats_sent.elapsed() >= std::time::Duration::from_secs(2) {
                    stats_sent = std::time::Instant::now();
                    let _ = tx_out.send(LabEvent::Stats(lab.stats(), batcher.pending()));
                }
                if disconnected || failures_in_row > 1_000 {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(LabHandle { tx, rx: std::sync::Mutex::new(rx), root })
}

#[derive(Default)]
pub(crate) struct TickFlow {
    pub symbols: HashMap<String, SymbolTicks>,
    pub slots: Vec<TickSlot>,
    pub broker: Option<Registry>,
    pub synthetic: Option<Registry>,
    pub pending_meta: HashMap<String, TickMeta>,
    pub ticket_meta: HashMap<i64, TickMeta>,
    pub exits: VecDeque<ExitDecision>,
    pub totals: TickTotals,
    pub lab: Option<LabHandle>,
    pub lab_stats: LabStats,
    pub lab_pending: usize,
    pub lab_written: u64,
    pub lab_errors: u64,
    pub lab_last_error: Option<String>,
    pub lab_dropped: u64,
    pub lab_last_batch: Option<BatchMeta>,
    pub lab_last_verify: Option<VerifyReport>,
    pub lab_last_retention: Option<(u64, Vec<String>)>,
    pub models_saved_ms: TimestampMs,
    pub last_backtest: Option<serde_json::Value>,
}

// ------------------------------------------------------------------ view

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelSummary {
    pub id: String,
    pub version: u32,
    pub updates: u64,
    pub scored: u64,
    pub brier: Option<f64>,
    pub base_brier: Option<f64>,
    pub created_ms: TimestampMs,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RegistryView {
    pub data_origin: String,
    pub in_memory: usize,
    pub total_seen: u64,
    pub validated: bool,
    pub status: String,
    pub drift_active: bool,
    pub champion: ModelSummary,
    pub challengers: Vec<ModelSummary>,
    pub previous: Vec<ModelSummary>,
    pub stats: LearnStats,
    pub events: Vec<LearnEvent>,
    pub by_strategy: Vec<(String, u32, f64, f64)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TickSymbolView {
    pub symbol: String,
    pub stats: SequencerStats,
    pub features: Option<TickFeatures>,
    pub context: MarketContext,
    pub last_decision: Option<Decision>,
    pub decisions: Vec<Decision>,
    pub recent: Vec<(TimestampMs, f64, f64)>,
    pub buys: u64,
    pub sells: u64,
    pub waits: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TickStrategyView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub stage: String,
    pub enabled: bool,
    pub signals: u64,
    pub params: serde_json::Value,
    pub weight: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LabView {
    pub enabled: bool,
    pub root: String,
    pub stats: LabStats,
    pub pending: usize,
    pub written: u64,
    pub errors: u64,
    pub dropped: u64,
    pub last_batch: Option<BatchMeta>,
    pub last_error: Option<String>,
    pub last_verify: Option<VerifyReport>,
    pub last_retention: Option<(u64, Vec<String>)>,
    pub batch_ticks: usize,
    pub retention_days: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TickView {
    pub enabled: bool,
    pub trading: bool,
    pub sl_mode: SlMode,
    pub windows_ms: Vec<i64>,
    pub symbols: Vec<TickSymbolView>,
    pub strategies: Vec<TickStrategyView>,
    pub exits: Vec<ExitDecision>,
    pub open: Vec<(i64, String, String, f64, f64)>,
    pub learning: Vec<RegistryView>,
    pub lab: LabView,
    pub totals: TickTotals,
    pub last_backtest: Option<serde_json::Value>,
}

fn model_summary(m: &aegis_tick::learn::OnlineModel) -> ModelSummary {
    ModelSummary { id: m.id.clone(), version: m.version, updates: m.updates, scored: m.score.n, brier: m.score.brier(), base_brier: m.score.base_brier(), created_ms: m.created_ms }
}

fn registry_view(origin: &str, r: &Registry) -> RegistryView {
    RegistryView {
        data_origin: origin.into(),
        in_memory: r.memory.len(),
        total_seen: r.memory.total_seen,
        validated: r.champion_validated,
        status: r.validation_status(),
        drift_active: r.drift_active,
        champion: model_summary(&r.champion),
        challengers: r.challengers.iter().map(model_summary).collect(),
        previous: r.previous.iter().map(model_summary).collect(),
        stats: r.stats.clone(),
        events: r.events.iter().rev().take(40).cloned().collect(),
        by_strategy: r.memory.by_strategy(),
    }
}

/// Persisted model state (the experiences themselves live in the `experiences` table).
#[derive(Serialize, Deserialize)]
struct SavedModels {
    champion: aegis_tick::learn::OnlineModel,
    challengers: Vec<aegis_tick::learn::OnlineModel>,
    previous: Vec<aegis_tick::learn::OnlineModel>,
    champion_validated: bool,
    drift: aegis_tick::learn::PageHinkley,
    drift_active: bool,
    stats: LearnStats,
    events: VecDeque<LearnEvent>,
}

impl Engine {
    fn data_origin_key(&self) -> &'static str {
        if self.terminal() == Some(TerminalKind::Simulator) {
            "synthetic"
        } else {
            "broker"
        }
    }

    // ------------------------------------------------------------ start-up

    pub(crate) async fn load_tickflow(&mut self) {
        let now = now_ms();
        let stored = self.store.load_strategies().await.unwrap_or_default();
        let mut slots = Vec::new();
        for s in default_tick_strategies() {
            let id = s.id().to_string();
            let slot = match stored.iter().find(|r| r.strategy_id == id) {
                Some(r) => {
                    let stage = StrategyStage::parse(&r.stage).unwrap_or(StrategyStage::Research);
                    match build_tick_strategy(&id, &r.config) {
                        Ok(b) => TickSlot { strategy: b, stage, enabled: r.enabled, signals: 0 },
                        Err(_) => TickSlot { strategy: s, stage: StrategyStage::Research, enabled: r.enabled, signals: 0 },
                    }
                }
                None => {
                    let _ = self
                        .store
                        .upsert_strategy(&aegis_data::StrategyRow { strategy_id: id.clone(), name: s.name().into(), stage: "research".into(), enabled: true, config: s.params() })
                        .await;
                    TickSlot { strategy: s, stage: StrategyStage::Research, enabled: true, signals: 0 }
                }
            };
            slots.push(slot);
        }
        self.tick.slots = slots;
        for origin in ["broker", "synthetic"] {
            let mut r = Registry::new(self.cfg.tick.learn.clone(), now);
            let rows = self.store.load_experiences(origin, self.cfg.tick.learn.memory_capacity as i64).await.unwrap_or_default();
            let saved: Option<SavedModels> = self.store.kv_get(&format!("tick_models:{origin}")).await.ok().flatten();
            let mut n = 0;
            for v in rows {
                if let Ok(e) = serde_json::from_value::<Experience>(v) {
                    if saved.is_some() {
                        r.memory.add(e);
                    } else {
                        r.learn(e);
                    }
                    n += 1;
                }
            }
            if let Some(s) = saved {
                r.champion = s.champion;
                r.challengers = s.challengers;
                r.previous = s.previous;
                r.champion_validated = s.champion_validated;
                r.drift = s.drift;
                r.drift_active = s.drift_active;
                r.stats = s.stats;
                r.events = s.events;
            }
            if n > 0 {
                self.log("info", "learning", format!("Fast Learning ({origin}): {n} expériences rechargées, {}", r.validation_status()));
            }
            if origin == "broker" {
                self.tick.broker = Some(r);
            } else {
                self.tick.synthetic = Some(r);
            }
        }
        if let Ok(Some(m)) = self.store.kv_get::<HashMap<i64, TickMeta>>("tick_ticket_meta").await {
            self.tick.ticket_meta = m;
        }
        if self.cfg.ticklab.enabled && self.cfg.tick.enabled {
            let root = self.cfg.engine.data_dir.join("ticks");
            match spawn_lab(root.clone(), self.cfg.ticklab.clone()) {
                Ok(h) => self.tick.lab = Some(h),
                Err(e) => {
                    self.tick.lab_last_error = Some(e.clone());
                    self.log("error", "ticklab", format!("archive des ticks indisponible ({}): {e}", root.display()));
                }
            }
        }
    }

    fn registry_mut(&mut self) -> &mut Registry {
        let key = self.data_origin_key();
        let now = now_ms();
        let cfg = self.cfg.tick.learn.clone();
        let slot = if key == "synthetic" { &mut self.tick.synthetic } else { &mut self.tick.broker };
        slot.get_or_insert_with(|| Registry::new(cfg, now))
    }

    // ------------------------------------------------------------ ticks

    pub(crate) async fn on_rich_tick(&mut self, symbol: &str, raw: RichTick) {
        let now = now_ms();
        self.tick.totals.frames += 1;
        let point = self.specs.get(symbol).map(|s| s.point).unwrap_or(0.0);
        let cfg = self.cfg.tick.clone();
        let entry = self.tick.symbols.entry(symbol.to_string()).or_insert_with(|| SymbolTicks {
            seq: TickSequencer::new(cfg.sequencer.clone(), point),
            win: TickWindows::new(cfg.features.clone(), point),
            features: None,
            context: MarketContext::default(),
            context_ms: 0,
            context_dirty: true,
            last_entry_ms: 0,
            last_decision: None,
            decisions: VecDeque::new(),
            recent: VecDeque::new(),
            last_recv_ms: now,
            waits: 0,
            buys: 0,
            sells: 0,
        });
        if point > 0.0 {
            entry.seq.set_point(point);
            entry.win.set_point(point);
        }
        let outcome = entry.seq.push(raw);
        let recovery = entry.seq.take_recovery_requests();
        let (tick, live) = match outcome {
            SeqOutcome::Accepted(t) => (t, true),
            SeqOutcome::Late(t) => (t, false),
            SeqOutcome::Duplicate | SeqOutcome::Rejected(_) => {
                if !recovery.is_empty() {
                    self.v1_gap(Some(symbol));
                }
                for r in recovery {
                    if !self.collect_recovery(symbol, r.from_ms, r.to_ms) {
                        let _ = self.send_raw_pub(aegis_protocol::Body::TickReq { symbol: symbol.to_string(), from: r.from_ms, to: r.to_ms, rid: 0 });
                    }
                }
                return;
            }
        };
        // archive every valid tick (live, late and recovered alike)
        if let Some(lab) = &self.tick.lab {
            if lab.tx.try_send(LabMsg::Tick(symbol.to_string(), point, tick)).is_err() {
                self.tick.lab_dropped += 1;
            }
        }
        if !recovery.is_empty() {
            self.v1_gap(Some(symbol));
        }
        for r in recovery {
            // AEGIS V1 (connector 1.33): the hole is filled by the history collector (complete
            // answer checked, archived without duplicate, never analysed live).
            if self.collect_recovery(symbol, r.from_ms, r.to_ms) {
                self.log("warn", "tick", format!("{symbol}: ticks manquants entre {} et {}: plage confiée à la collecte de l'historique", format_ts(r.from_ms), format_ts(r.to_ms)));
                continue;
            }
            if self.send_raw_pub(aegis_protocol::Body::TickReq { symbol: symbol.to_string(), from: r.from_ms, to: r.to_ms, rid: 0 }).is_ok() {
                self.log("warn", "tick", format!("{symbol}: ticks manquants entre {} et {}: récupération demandée au terminal", format_ts(r.from_ms), format_ts(r.to_ms)));
            }
        }
        if !live {
            return;
        }
        self.tick.totals.accepted += 1;
        self.v1_on_tick(symbol, &tick, now).await;
        let basic = tick.to_tick();
        self.track_excursions(symbol, &basic);
        let closed = self.market.on_tick(symbol, basic, now);
        for bar in closed {
            self.on_closed_bar(bar).await;
        }
        if !cfg.enabled {
            return;
        }
        let started = std::time::Instant::now();
        let Some(st) = self.tick.symbols.get_mut(symbol) else { return };
        st.win.push(&tick);
        st.last_recv_ms = now;
        st.recent.push_back((tick.ts_ms, tick.bid, tick.ask));
        while st.recent.len() > 600 {
            st.recent.pop_front();
        }
        let Some(mut features) = st.win.features() else { return };
        features.symbol = symbol.to_string();
        st.features = Some(features.clone());
        // The candle context changes only when a candle closes (flag set by on_closed_bar), and
        // is then recomputed at most once per second (a fast replay can close a candle on every
        // tick); news and costs are refreshed every 10 s. The structure analysis is too heavy to
        // repeat on the event loop for nothing.
        if (st.context_dirty && now - st.context_ms >= 1_000) || now - st.context_ms >= 10_000 {
            st.context_dirty = false;
            st.context_ms = now;
            let ctx = self.market_context(symbol, now);
            if let Some(st) = self.tick.symbols.get_mut(symbol) {
                st.context = ctx;
            }
        }
        self.tick_exits(symbol, &features, now).await;
        self.tick_decide(symbol, &features, now).await;
        // Strategies launched by hand (Strategy Studio): evaluated one by one, independently
        // of the research fusion above.
        self.studio_on_tick(symbol, &features, now).await;
        let us = started.elapsed().as_secs_f64() * 1e6;
        let t = &mut self.tick.totals;
        t.evaluations += 1;
        t.eval_us_mean += (us - t.eval_us_mean) / t.evaluations as f64;
        t.eval_us_max = t.eval_us_max.max(us);
    }

    /// A candle closed: the tick context of this instrument must be recomputed.
    pub(crate) fn tick_context_dirty(&mut self, symbol: &str) {
        if let Some(st) = self.tick.symbols.get_mut(symbol) {
            st.context_dirty = true;
        }
    }

    pub(crate) fn send_raw_pub(&mut self, body: aegis_protocol::Body) -> Result<(), String> {
        let Some(conn) = self.conn.as_mut() else { return Err("terminal déconnecté".into()) };
        self.out_tx.try_send(body).map_err(|_| "file d'envoi saturée".to_string())?;
        conn.frames_out += 1;
        Ok(())
    }

    /// Candle context (M1..H1), news and costs at this instant. Uses closed candles only.
    pub(crate) fn market_context(&self, symbol: &str, now: TimestampMs) -> MarketContext {
        let mut score = 0.0f64;
        let mut total = 0.0;
        let mut parts = Vec::new();
        for (tf, w) in [(Timeframe::M1, 0.15), (Timeframe::M5, 0.25), (Timeframe::M15, 0.3), (Timeframe::H1, 0.3)] {
            let bars = self.market.candles_tail(symbol, tf, 300);
            if bars.is_empty() {
                continue;
            }
            let r = aegis_market::mtf::read_tf(tf, &bars);
            if !r.available {
                parts.push(format!("{tf} indisponible"));
                continue;
            }
            total += w;
            match r.bias.side() {
                Some(Side::Buy) => {
                    score += w;
                    parts.push(format!("{tf} haussier"));
                }
                Some(Side::Sell) => {
                    score -= w;
                    parts.push(format!("{tf} baissier"));
                }
                None => parts.push(format!("{tf} neutre")),
            }
        }
        let mtf_bias = if total > 0.0 && score.abs() > 1e-9 { Some((if score > 0.0 { Side::Buy } else { Side::Sell }, (score.abs() / total).min(1.0))) } else { None };
        let regime = self.market.snapshot(symbol, now).map(|m| m.regime(Timeframe::M5).label().to_string()).unwrap_or_default();
        let (commission_points, slippage_points) = match self.specs.get(symbol) {
            Some(s) => {
                let per_point = s.price_distance_value(s.point, 1.0);
                let rc = self.risk.config();
                let c = if per_point > 0.0 { rc.commission_per_lot_round_turn / per_point } else { 0.0 };
                (c, self.latency.median_slippage(symbol, 20).unwrap_or(rc.expected_slippage_points).max(0.0))
            }
            None => (0.0, 0.0),
        };
        let news = self.news_assessment(symbol, now);
        let since = self
            .news_events
            .iter()
            .filter(|e| e.impact == aegis_news::Impact::High && e.ts_ms <= now && symbol.contains(e.currency.as_str()))
            .map(|e| e.ts_ms)
            .max()
            .map(|t| (now - t) as f64 / 60_000.0);
        MarketContext {
            mtf_bias,
            mtf_summary: parts.join(", "),
            regime,
            commission_points,
            slippage_points,
            news_blocked: news.recommendation == aegis_news::Recommendation::Suspended,
            news_caution: news.recommendation == aegis_news::Recommendation::Caution,
            news_reason: news.reasons.join(" ; "),
            minutes_since_major_news: since,
            bars: std::sync::Arc::new(ctx_bars(&self.market.candles_tail(symbol, Timeframe::M1, 300))),
            bars_tf: "M1".into(),
            forming_m1: None,
        }
    }

    async fn tick_decide(&mut self, symbol: &str, f: &TickFeatures, now: TimestampMs) {
        let cfg = self.cfg.tick.clone();
        let Some(st) = self.tick.symbols.get(symbol) else { return };
        if f.ts_ms - st.last_decision.as_ref().map(|d| d.ts_ms).unwrap_or(0) < cfg.fusion.min_interval_ms {
            return;
        }
        let mut ctx = st.context.clone();
        // The context is refreshed once per second; the candle in progress is taken now.
        ctx.forming_m1 = self.market.forming(symbol, Timeframe::M1).map(|c| ctx_bars(&[c])[0]);
        let mode = self.mode;
        let registry_weights: HashMap<String, f64> = {
            let r = if self.data_origin_key() == "synthetic" { self.tick.synthetic.as_ref() } else { self.tick.broker.as_ref() };
            self.tick.slots.iter().map(|s| (s.strategy.id().to_string(), r.map(|r| r.strategy_weight(s.strategy.id())).unwrap_or(1.0))).collect()
        };
        let active: Vec<(&dyn TickStrategy, f64)> = self
            .tick
            .slots
            .iter()
            .filter(|s| s.enabled && s.stage != StrategyStage::Disabled)
            .map(|s| (s.strategy.as_ref(), registry_weights.get(s.strategy.id()).copied().unwrap_or(1.0)))
            .collect();
        let d = fusion::decide(symbol, f, &ctx, &active, &cfg.fusion);
        drop(active);
        for s in &d.signals {
            if let Some(slot) = self.tick.slots.iter_mut().find(|x| x.strategy.id() == s.strategy_id) {
                slot.signals += 1;
            }
        }
        let st = self.tick.symbols.get_mut(symbol).expect("present");
        match d.action {
            DecisionAction::Buy => st.buys += 1,
            DecisionAction::Sell => st.sells += 1,
            DecisionAction::Wait => st.waits += 1,
        }
        let keep = d.action != DecisionAction::Wait || st.decisions.back().is_none_or(|x| d.ts_ms - x.ts_ms >= 5_000 || x.action != DecisionAction::Wait);
        if keep {
            st.decisions.push_back(d.clone());
            while st.decisions.len() > 120 {
                st.decisions.pop_front();
            }
        }
        st.last_decision = Some(d.clone());
        let Some(side) = d.action.side() else { return };
        if !cfg.trading || now - st.last_entry_ms < cfg.entry_min_interval_ms {
            return;
        }
        let open_here = self.tick.ticket_meta.values().filter(|m| m.symbol == symbol).count() + self.tick.pending_meta.values().filter(|m| m.symbol == symbol).count();
        if open_here >= cfg.max_positions_per_symbol || self.inflight.values().any(|s| s == symbol) {
            return;
        }
        st.last_entry_ms = now;
        let Some(spec) = self.specs.get(symbol).cloned() else { return };
        let strategy_id = d.strategy_id.clone().unwrap_or_default();
        let Some(slot) = self.tick.slots.iter().find(|s| s.strategy.id() == strategy_id) else { return };
        let stage = slot.stage;
        let stage_allows = match mode {
            Mode::Monitor => true,
            Mode::DemoAuto => matches!(stage, StrategyStage::Demo | StrategyStage::LiveApproved),
            Mode::LiveAuto => stage == StrategyStage::LiveApproved,
        };
        if !stage_allows {
            let why = format!("pipeline: non transmis — {strategy_id} au stade « {} » ne peut pas trader en {}", stage.label(), mode.label());
            if let Some(st) = self.tick.symbols.get_mut(symbol) {
                if let Some(d) = st.last_decision.as_mut() {
                    d.reasons.push(why.clone());
                }
                if let Some(d) = st.decisions.back_mut() {
                    d.reasons.push(why);
                }
            }
            return;
        }
        let features = f.vector();
        let alignment = ctx.mtf_bias.map(|(b, s)| if b == side { s } else { -s }).unwrap_or(0.0);
        let input = aegis_tick::learn::model_input(&features, side, alignment);
        let learned_probability = self.registry_mut().probability(&input);
        // Comparable past situations of this strategy (experience memory), shown with the decision.
        let k = self.cfg.tick.learn.neighbours;
        let nb = self.registry_mut().memory.similar(&input, Some(&strategy_id), k);
        let similar = if nb.found > 0 {
            format!("situations comparables ({} plus proches, {strategy_id}): réussite {:.0} %, net moyen {:+.3}", nb.found, nb.win_rate * 100.0, nb.mean_net)
        } else {
            format!("situations comparables: aucune expérience de {strategy_id} en mémoire")
        };
        let mut d = d;
        d.reasons.push(similar.clone());
        if let Some(st) = self.tick.symbols.get_mut(symbol) {
            if let Some(x) = st.last_decision.as_mut() {
                x.reasons.push(similar.clone());
            }
            if let Some(x) = st.decisions.back_mut() {
                x.reasons.push(similar);
            }
        }
        let news_state = if ctx.news_blocked { "suspended" } else if ctx.news_caution { "caution" } else { "allowed" }.to_string();
        let regime = self.market.snapshot(symbol, now).map(|m| m.regime(Timeframe::M1)).unwrap_or(Regime::Unknown);
        self.tick.totals.proposals += 1;
        // The broker refuses SL/TP closer than its minimum distance, measured when the order
        // arrives: keep a margin of the spread plus 2 points for the price moving meanwhile.
        let min_pts = spec.stops_level_points + f.spread_points + 2.0;
        if spec.stops_level_points > 0.0 && (d.tp_points < min_pts || d.sl_points < min_pts) {
            d.reasons.push(format!(
                "distances portées au minimum du broker + marge ({min_pts:.1} pts): cible {:.1} → {:.1}, stop {:.1} → {:.1}",
                d.tp_points,
                d.tp_points.max(min_pts),
                d.sl_points,
                d.sl_points.max(min_pts)
            ));
            d.tp_points = d.tp_points.max(min_pts);
            d.sl_points = d.sl_points.max(min_pts);
        }
        let intent = SignalIntent {
            side,
            sl_distance: d.sl_points * spec.point,
            tp_distance: d.tp_points * spec.point,
            reason: format!(
                "[tick] {}",
                d.signals.iter().find(|x| x.strategy_id == strategy_id).map(|x| format!("{}: {}", x.strategy_id, x.reason)).unwrap_or_else(|| d.reasons.first().cloned().unwrap_or_default())
            ),
            evidence: d.features.iter().map(|(k, v)| (k.clone(), *v)).collect(),
        };
        let src = EntrySource {
            strategy_id,
            stage,
            regimes_ok: true,
            regime,
            tick: Some(TickEntry {
                decision: d,
                learned_probability,
                features,
                context_alignment: alignment,
                news_state,
                virtual_sl: cfg.sl_mode == SlMode::Virtual,
                emergency_sl_multiple: cfg.emergency_sl_multiple,
                no_individual_stop: false,
                launch_id: None,
                sub_strategy: None,
            }),
            launch: None,
        };
        let out = self.handle_entry_from(src, symbol, Timeframe::M1, now, intent).await;
        if out.cid.is_some() {
            self.tick.totals.entries_sent += 1;
        }
        // Show on the decision what the common pipeline (checks, probability, risk) concluded.
        let verdict = match out.outcome.as_str() {
            "approved" => format!("pipeline: ordre envoyé (décision {})", out.decision_id),
            "observed" => format!("pipeline: observé en MONITOR (décision {}){}", out.decision_id, if out.failures.len() > 1 { format!(" — bloquerait: {}", out.failures.iter().filter(|f| !f.starts_with("mode:")).cloned().collect::<Vec<_>>().join(" ; ")) } else { String::new() }),
            _ => format!("pipeline: REFUSÉ (décision {}) — {}", out.decision_id, out.failures.join(" ; ")),
        };
        if let Some(st) = self.tick.symbols.get_mut(symbol) {
            if let Some(d) = st.last_decision.as_mut() {
                d.reasons.push(verdict.clone());
            }
            if let Some(d) = st.decisions.back_mut() {
                d.reasons.push(verdict);
            }
        }
    }

    /// Called by the entry pipeline once a tick order has been sent.
    pub(crate) fn tick_note_entry(&mut self, cid: &str, t: &TickEntry, sl_distance: f64, point: f64) {
        let d = &t.decision;
        let p = if point > 0.0 { point } else { 1e-5 };
        let meta = TickMeta {
            decision_id: String::new(),
            strategy_id: d.strategy_id.clone().unwrap_or_default(),
            symbol: d.symbol.clone(),
            side: d.action.side().unwrap_or(Side::Buy),
            features: t.features.clone(),
            context_alignment: t.context_alignment,
            news_state: t.news_state.clone(),
            expected_net_points: d.net_target_points,
            cost_points: d.cost_points,
            entry_spread_points: d.features.get("spread_points").copied().unwrap_or(0.0),
            // No individual stop: the exit intelligence manages the position without a
            // tight stop; the broker keeps the Risk Guardian's emergency stop.
            virtual_sl_points: if t.virtual_sl && !t.no_individual_stop { sl_distance / p } else { 0.0 },
            launch_id: t.launch_id.clone(),
            sub_strategy: t.sub_strategy.clone(),
            point: p,
            opened_ms: now_ms(),
            entry: d.price,
            mfe_points: 0.0,
            mae_points: 0.0,
            net: 0.0,
            gross: 0.0,
            costs: 0.0,
            partial_done: false,
            last_exit_eval_ms: 0,
        };
        self.tick.pending_meta.insert(cid.to_string(), meta);
    }

    pub(crate) async fn tick_on_filled(&mut self, cid: &str, ticket: i64, price: f64) {
        if let Some(mut m) = self.tick.pending_meta.remove(cid) {
            if price > 0.0 {
                m.entry = price;
            }
            m.opened_ms = now_ms();
            self.tick.ticket_meta.insert(ticket, m);
            let _ = self.store.kv_set("tick_ticket_meta", &self.tick.ticket_meta).await;
        }
    }

    pub(crate) fn tick_on_not_executed(&mut self, cid: &str) {
        self.tick.pending_meta.remove(cid);
    }

    pub(crate) fn tick_owns(&self, ticket: i64) -> bool {
        self.tick.ticket_meta.contains_key(&ticket)
    }

    pub(crate) fn tick_on_deal(&mut self, d: &Deal) {
        if let Some(m) = self.tick.ticket_meta.get_mut(&d.position_ticket) {
            m.net += d.net();
            m.gross += d.profit;
            m.costs += d.commission + d.swap + d.fee;
        }
    }

    /// Positions gone from the broker snapshot: learn from the finished tick trades.
    pub(crate) async fn tick_on_closed(&mut self, tickets: &[i64]) {
        let origin_key = self.data_origin_key();
        let kind = if origin_key == "synthetic" { "simulator" } else if self.account.as_ref().is_some_and(|a| a.trade_mode == AccountTradeMode::Real) { "live" } else { "demo" };
        let mut changed = false;
        for t in tickets {
            let Some(m) = self.tick.ticket_meta.remove(t) else { continue };
            changed = true;
            self.studio_note_closed(&m.strategy_id, m.sub_strategy.as_deref(), m.net);
            let e = Experience {
                id: format!("{kind}-{t}"),
                ts_ms: now_ms(),
                symbol: m.symbol.clone(),
                strategy_id: m.strategy_id.clone(),
                side: m.side,
                origin: kind.into(),
                features: m.features.clone(),
                context_alignment: m.context_alignment,
                news_state: m.news_state.clone(),
                expected_net: m.expected_net_points,
                net: m.net,
                gross: m.gross,
                costs: m.costs,
                slippage_points: 0.0,
                mfe_points: m.mfe_points,
                mae_points: m.mae_points,
                hold_ms: now_ms() - m.opened_ms,
                exit_reason: String::new(),
            };
            self.learn_experience(e, origin_key).await;
        }
        if changed {
            let _ = self.store.kv_set("tick_ticket_meta", &self.tick.ticket_meta).await;
        }
    }

    pub(crate) async fn learn_experience(&mut self, e: Experience, data_origin: &str) {
        let payload = serde_json::to_value(&e).unwrap_or_default();
        match self.store.insert_experience(&e.id, e.ts_ms, &e.symbol, &e.strategy_id, &e.origin, data_origin, e.net, &payload).await {
            Ok(false) => return, // already learned
            Ok(true) => {}
            Err(err) => self.log("warn", "learning", format!("expérience {} non enregistrée: {err}", e.id)),
        }
        let now = now_ms();
        let cfg = self.cfg.tick.learn.clone();
        let r = if data_origin == "synthetic" { self.tick.synthetic.get_or_insert_with(|| Registry::new(cfg, now)) } else { self.tick.broker.get_or_insert_with(|| Registry::new(cfg, now)) };
        let before = (r.stats.promotions, r.stats.drifts, r.champion_validated);
        let us = r.learn(e.clone());
        let after = (r.stats.promotions, r.stats.drifts, r.champion_validated);
        let status = r.validation_status();
        self.tick.totals.experiences += 1;
        if e.origin != "backtest" {
            self.log("info", "learning", format!("expérience {} ({} {}, net {:+.2}) apprise en {us:.0} µs — {status}", e.id, e.strategy_id, e.symbol, e.net));
        }
        if before != after {
            self.log("info", "learning", format!("Fast Learning ({data_origin}): {status}"));
            self.audit("learning", "tick_model_change", json!({ "data_origin": data_origin, "status": status })).await;
        }
    }

    async fn tick_exits(&mut self, symbol: &str, f: &TickFeatures, now: TimestampMs) {
        let cfg = self.cfg.tick.clone();
        let tickets: Vec<i64> = self.tick.ticket_meta.iter().filter(|(_, m)| m.symbol == symbol).map(|(t, _)| *t).collect();
        for ticket in tickets {
            let Some(p) = self.positions.iter().find(|p| p.ticket == ticket).cloned() else { continue };
            let last_recv = self.tick.symbols.get(symbol).map(|s| s.last_recv_ms).unwrap_or(now);
            let Some(m) = self.tick.ticket_meta.get_mut(&ticket) else { continue };
            let s = p.side.sign();
            let px = if p.side == Side::Buy { f.bid } else { f.ask };
            let gain = (px - p.price_open) * s / m.point;
            m.mfe_points = m.mfe_points.max(gain);
            m.mae_points = m.mae_points.min(gain);
            if now - m.last_exit_eval_ms < cfg.exit_interval_ms {
                continue;
            }
            m.last_exit_eval_ms = now;
            let ps = PositionState {
                ticket,
                side: p.side,
                entry: p.price_open,
                open_ts: m.opened_ms,
                point: m.point,
                tp: p.tp,
                sl: p.sl,
                virtual_sl_points: m.virtual_sl_points,
                cost_points: m.cost_points,
                entry_spread_points: m.entry_spread_points,
                mfe_points: m.mfe_points,
                partial_done: m.partial_done,
                last_tick_recv_ms: last_recv,
            };
            let d = aegis_tick::exit::assess(&ps, f, now, &cfg.exit);
            if d.action == aegis_tick::ExitAction::Hold {
                continue;
            }
            self.tick.exits.push_back(d.clone());
            while self.tick.exits.len() > 200 {
                self.tick.exits.pop_front();
            }
            if !self.mode.can_execute() {
                continue;
            }
            if self.modifying.get(&ticket).is_some_and(|t| now - *t < 3_000) {
                continue;
            }
            let cap = match d.action {
                aegis_tick::ExitAction::SecureProfit | aegis_tick::ExitAction::AdjustTp => aegis_autonomy::Capability::ModifyProtections,
                _ => aegis_autonomy::Capability::ClosePositions,
            };
            let permission = self.permit(cap, aegis_autonomy::Requester::PositionIntelligence);
            if !permission.allowed && d.action != aegis_tick::ExitAction::EmergencyClose {
                continue;
            }
            let reason = format!("{}: {}", d.action.label(), d.reason);
            let r = match d.action {
                aegis_tick::ExitAction::Close | aegis_tick::ExitAction::EmergencyClose => self.close_position(&p, None, &reason).await,
                aegis_tick::ExitAction::PartialClose => {
                    let spec = self.specs.get(symbol).cloned();
                    match spec.map(|s| s.normalize_volume(p.volume / 2.0)).filter(|v| *v > 0.0 && *v < p.volume) {
                        Some(v) => {
                            let r = self.close_position(&p, Some(v), &reason).await;
                            if r.is_ok() {
                                if let Some(m) = self.tick.ticket_meta.get_mut(&ticket) {
                                    m.partial_done = true;
                                }
                            }
                            r
                        }
                        None => Err("volume trop petit pour une clôture partielle".into()),
                    }
                }
                aegis_tick::ExitAction::SecureProfit | aegis_tick::ExitAction::AdjustTp => {
                    let spec = self.specs.get(symbol).cloned();
                    let lvl = d.new_level.unwrap_or(0.0);
                    let (sl, tp) = if d.action == aegis_tick::ExitAction::SecureProfit { (lvl, p.tp) } else { (p.sl, lvl) };
                    let (sl, tp) = spec.map(|s| (s.round_price(sl), s.round_price(tp))).unwrap_or((sl, tp));
                    match self.executor.submit_modify(&p, sl, tp, &reason, now).await {
                        Ok(body) => self.dispatch_command(body, &format!("{} position {ticket}", d.action.label()), &reason).await,
                        Err(e) => Err(e.to_string()),
                    }
                }
                aegis_tick::ExitAction::Hold => continue,
            };
            match r {
                Ok(_) => {
                    self.modifying.insert(ticket, now);
                    self.tick.totals.exits_sent += 1;
                    self.audit("tick", "tick_exit", json!({ "ticket": ticket, "action": d.action, "reason": d.reason, "gain_points": d.gain_points, "net_points": d.net_points })).await;
                }
                Err(e) => self.log("warn", "tick", format!("{} position {ticket} non exécuté: {e}", d.action.label())),
            }
        }
    }

    // ------------------------------------------------------------ timer and view

    pub(crate) async fn tick_timer(&mut self, now: TimestampMs) {
        let mut events = Vec::new();
        if let Some(lab) = &self.tick.lab {
            if let Ok(rx) = lab.rx.lock() {
                while let Ok(ev) = rx.try_recv() {
                    events.push(ev);
                }
            }
        }
        for ev in events {
            match ev {
                LabEvent::Written(m) => {
                    self.tick.lab_written += 1;
                    self.tick.lab_last_batch = Some(m);
                }
                LabEvent::AlreadyArchived(symbol, n) => {
                    self.log("info", "tick", format!("{symbol}: {n} tick(s) en direct déjà présents dans l'archive (renvoyés après une reconnexion) : non réécrits"));
                }
                LabEvent::Failed(e) => {
                    self.tick.lab_errors += 1;
                    if self.tick.lab_last_error.as_deref() != Some(e.as_str()) {
                        self.log("error", "ticklab", format!("écriture d'un lot de ticks impossible (ticks conservés en mémoire): {e}"));
                    }
                    self.tick.lab_last_error = Some(e);
                }
                LabEvent::HistoryStored { symbol, rid, from, to, result } => self.collect_on_stored(&symbol, rid, from, to, result),
                LabEvent::Coverage(c) => self.collect_on_coverage(c),
                LabEvent::Stats(s, pending) => {
                    self.tick.lab_stats = s;
                    self.tick.lab_pending = pending;
                }
                LabEvent::Verified(r) => {
                    if !r.failed.is_empty() {
                        self.alert("warning", "ticklab", format!("{} lot(s) de ticks corrompu(s)", r.failed.len()));
                    }
                    self.log("info", "ticklab", format!("vérification de l'archive: {}/{} lots intacts, {} ticks", r.ok, r.checked, r.ticks));
                    self.tick.lab_last_verify = Some(r);
                }
                LabEvent::Retention(n, p) => {
                    if n > 0 || !p.is_empty() {
                        self.log("info", "ticklab", format!("rétention: {n} lot(s) supprimé(s), {} conservé(s) faute de vérification", p.len()));
                    }
                    self.tick.lab_last_retention = Some((n, p));
                }
            }
        }
        if now - self.tick.models_saved_ms >= 60_000 {
            self.tick.models_saved_ms = now;
            for (origin, r) in [("broker", self.tick.broker.as_ref()), ("synthetic", self.tick.synthetic.as_ref())] {
                let Some(r) = r else { continue };
                let saved = SavedModels {
                    champion: r.champion.clone(),
                    challengers: r.challengers.clone(),
                    previous: r.previous.clone(),
                    champion_validated: r.champion_validated,
                    drift: r.drift.clone(),
                    drift_active: r.drift_active,
                    stats: r.stats.clone(),
                    events: r.events.clone(),
                };
                let _ = self.store.kv_set(&format!("tick_models:{origin}"), &saved).await;
            }
        }
    }

    /// Write the partial batches before the engine stops (waits at most 5 s).
    pub(crate) fn tick_shutdown(&mut self) {
        let Some(lab) = self.tick.lab.take() else { return };
        if lab.tx.send(LabMsg::Flush).is_err() {
            return;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let Ok(rx) = lab.rx.lock() else { return };
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(std::time::Duration::from_millis(200)) {
                Ok(LabEvent::Stats(_, 0)) => break,
                Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
    }

    pub(crate) fn tick_view(&self) -> TickView {
        let reg_for = |r: Option<&Registry>, s: &str| r.map(|r| r.strategy_weight(s)).unwrap_or(1.0);
        let cur = if self.data_origin_key() == "synthetic" { self.tick.synthetic.as_ref() } else { self.tick.broker.as_ref() };
        let mut symbols: Vec<TickSymbolView> = self
            .tick
            .symbols
            .iter()
            .map(|(k, s)| TickSymbolView {
                symbol: k.clone(),
                stats: s.seq.stats.clone(),
                features: s.features.clone(),
                context: s.context.clone(),
                last_decision: s.last_decision.clone(),
                decisions: s.decisions.iter().rev().take(60).cloned().collect(),
                recent: s.recent.iter().copied().collect(),
                buys: s.buys,
                sells: s.sells,
                waits: s.waits,
            })
            .collect();
        symbols.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        let mut learning = Vec::new();
        if let Some(r) = &self.tick.broker {
            learning.push(registry_view("broker", r));
        }
        if let Some(r) = &self.tick.synthetic {
            learning.push(registry_view("synthetic", r));
        }
        TickView {
            enabled: self.cfg.tick.enabled,
            trading: self.cfg.tick.trading,
            sl_mode: self.cfg.tick.sl_mode,
            windows_ms: self.cfg.tick.features.windows_ms.clone(),
            symbols,
            strategies: self
                .tick
                .slots
                .iter()
                .map(|s| TickStrategyView {
                    id: s.strategy.id().into(),
                    name: s.strategy.name().into(),
                    description: s.strategy.description().into(),
                    stage: s.stage.as_str().into(),
                    enabled: s.enabled,
                    signals: s.signals,
                    params: s.strategy.params(),
                    weight: reg_for(cur, s.strategy.id()),
                })
                .collect(),
            exits: self.tick.exits.iter().rev().take(60).cloned().collect(),
            open: self.tick.ticket_meta.iter().map(|(t, m)| (*t, m.symbol.clone(), m.strategy_id.clone(), m.mfe_points, m.mae_points)).collect(),
            learning,
            lab: LabView {
                enabled: self.tick.lab.is_some(),
                root: self.tick.lab.as_ref().map(|l| l.root.display().to_string()).unwrap_or_default(),
                stats: self.tick.lab_stats.clone(),
                pending: self.tick.lab_pending,
                written: self.tick.lab_written,
                errors: self.tick.lab_errors,
                dropped: self.tick.lab_dropped,
                last_batch: self.tick.lab_last_batch.clone(),
                last_error: self.tick.lab_last_error.clone(),
                last_verify: self.tick.lab_last_verify.clone(),
                last_retention: self.tick.lab_last_retention.clone(),
                batch_ticks: self.cfg.ticklab.batch_ticks,
                retention_days: self.cfg.ticklab.retention_days,
            },
            totals: self.tick.totals.clone(),
            last_backtest: self.tick.last_backtest.clone(),
        }
    }

    // ------------------------------------------------------------ commands

    pub(crate) async fn cmd_tick_strategy(&mut self, id: &str, enabled: Option<bool>, stage: Option<StrategyStage>, params: Option<serde_json::Value>) -> crate::command::Reply {
        let Some(i) = self.tick.slots.iter().position(|s| s.strategy.id() == id) else { return Err(format!("stratégie tick inconnue: {id}")) };
        if let Some(p) = &params {
            self.tick.slots[i].strategy.set_params(p)?;
            // New parameters invalidate any evidence: back to research.
            self.tick.slots[i].stage = StrategyStage::Research;
        }
        if let Some(e) = enabled {
            self.tick.slots[i].enabled = e;
        }
        if let Some(st) = stage {
            if matches!(st, StrategyStage::Demo | StrategyStage::LiveApproved) {
                let key = crate::engine::evidence_key(id, "*", "TICK");
                let has = self.evidence.iter().any(|(k, ev)| k.starts_with(&format!("{id}|")) && k.ends_with("|TICK") && ev.win_probability.is_some() && ev.net > 0.0);
                if !has {
                    return Err(format!("{id}: aucune validation hors échantillon positive (backtest tick d'au moins 30 transactions, résultat net positif) — la stratégie reste en recherche ({key})"));
                }
                if st == StrategyStage::LiveApproved && !self.evidence.iter().any(|(k, ev)| k.starts_with(&format!("{id}|")) && k.ends_with("|TICK") && ev.origin == DataOrigin::Broker) {
                    return Err(format!("{id}: l'approbation réelle exige une validation sur des ticks réels du broker"));
                }
            }
            self.tick.slots[i].stage = st;
        }
        let row = {
            let s = &self.tick.slots[i];
            aegis_data::StrategyRow { strategy_id: id.into(), name: s.strategy.name().into(), stage: s.stage.as_str().into(), enabled: s.enabled, config: s.strategy.params() }
        };
        let stage_label = self.tick.slots[i].stage.label();
        self.store.upsert_strategy(&row).await.map_err(|e| e.to_string())?;
        self.audit("user", "tick_strategy_changed", json!({ "id": id, "enabled": row.enabled, "stage": row.stage, "config": row.config })).await;
        Ok(format!("{id}: {} — {stage_label}", if row.enabled { "activée" } else { "désactivée" }))
    }

    pub(crate) async fn cmd_tick_rollback(&mut self, data_origin: &str) -> crate::command::Reply {
        let now = now_ms();
        let r = if data_origin == "synthetic" { self.tick.synthetic.as_mut() } else { self.tick.broker.as_mut() };
        let msg = r.ok_or("aucun moteur d'apprentissage")?.rollback(now)?;
        self.audit("user", "tick_model_rollback", json!({ "data_origin": data_origin, "detail": msg })).await;
        self.tick.models_saved_ms = 0;
        Ok(msg)
    }

    pub(crate) fn cmd_ticklab(&mut self, action: &str) -> crate::command::Reply {
        let Some(lab) = &self.tick.lab else { return Err("archive des ticks désactivée ou indisponible".into()) };
        let msg = match action {
            "flush" => LabMsg::Flush,
            "verify" => LabMsg::Verify,
            "retention" => LabMsg::Retention(self.cfg.ticklab.retention_days),
            other => return Err(format!("action inconnue: {other}")),
        };
        lab.tx.try_send(msg).map_err(|_| "archive occupée, réessayez".to_string())?;
        Ok(format!("archive des ticks: {action} demandé"))
    }

    /// Ask the terminal for the last `hours` of ticks of `symbol` (CopyTicksRange), 1 h per request.
    pub(crate) fn cmd_collect_ticks(&mut self, symbol: &str, hours: i64) -> crate::command::Reply {
        if !(1..=168).contains(&hours) {
            return Err("durée hors limites (1 à 168 h)".into());
        }
        let now = now_ms();
        let mut n = 0;
        for h in (0..hours).rev() {
            let to = now - h * 3_600_000;
            self.send_raw_pub(aegis_protocol::Body::TickReq { symbol: symbol.into(), from: to - 3_600_000, to, rid: 0 })?;
            n += 1;
        }
        Ok(format!("{n} demande(s) d'historique de ticks envoyée(s) pour {symbol}: les ticks reçus sont archivés"))
    }

    /// Tick backtest on archived ticks (runs in the background).
    pub(crate) fn start_tick_backtest(&mut self, req: TickBacktestRequest, reply: tokio::sync::oneshot::Sender<crate::command::Reply>) {
        let Some(lab) = &self.tick.lab else {
            let _ = reply.send(Err("archive des ticks indisponible".into()));
            return;
        };
        let root = lab.root.clone();
        let spec = self.specs.get(&req.symbol).cloned();
        let rc = self.risk.config().clone();
        let fcfg = self.cfg.tick.features.clone();
        let fusion_cfg = self.cfg.tick.fusion.clone();
        let exit_cfg = self.cfg.tick.exit.clone();
        let params: Vec<(String, serde_json::Value, f64)> = {
            let reg = if req.data_origin == "synthetic" { self.tick.synthetic.as_ref() } else { self.tick.broker.as_ref() };
            self.tick
                .slots
                .iter()
                .filter(|s| req.strategies.is_empty() || req.strategies.iter().any(|x| x == s.strategy.id()))
                .filter(|s| s.enabled)
                .map(|s| (s.strategy.id().to_string(), s.strategy.params(), reg.map(|r| r.strategy_weight(s.strategy.id())).unwrap_or(1.0)))
                .collect()
        };
        let candles: HashMap<Timeframe, Vec<Candle>> = [Timeframe::M1, Timeframe::M5, Timeframe::M15, Timeframe::H1].into_iter().map(|tf| (tf, self.market.candles(&req.symbol, tf))).collect();
        let news: Vec<(TimestampMs, String)> = self.news_events.iter().filter(|e| e.impact == aegis_news::Impact::High).map(|e| (e.ts_ms, e.currency.clone())).collect();
        let tx = self.internal_tx.clone();
        tokio::task::spawn_blocking(move || {
            let outcome = run_tick_backtest(&root, &req, spec, &rc, &fcfg, &fusion_cfg, &exit_cfg, &params, &candles, &news);
            let _ = tx.blocking_send(crate::command::Internal::TickBacktestDone { reply, req, outcome });
        });
    }

    pub(crate) async fn on_tick_backtest_done(&mut self, req: TickBacktestRequest, outcome: TickBacktestOutcome) -> crate::command::Reply {
        let (summary, experiences, per_strategy) = outcome?;
        let data_origin = req.data_origin.clone();
        let origin = if data_origin == "synthetic" { DataOrigin::Synthetic } else { DataOrigin::Broker };
        // Out-of-sample evidence per strategy (probability source for the risk pipeline).
        let run_id = new_id("tbt");
        for (sid, trades, wins, net) in &per_strategy {
            let ev = crate::view::EvidenceView {
                strategy_id: sid.clone(),
                symbol: req.symbol.clone(),
                timeframe: "TICK".into(),
                run_id: run_id.clone(),
                origin,
                trades: *trades,
                wins: *wins,
                net: *net,
                win_probability: if *trades >= 30 { aegis_strategy::wilson_lower_bound(*wins, *trades, 1.0) } else { None },
            };
            self.evidence.insert(crate::engine::evidence_key(sid, &req.symbol, "TICK"), ev.clone());
            let _ = self.store.kv_set(&format!("tick_evidence:{sid}:{}", req.symbol), &ev).await;
        }
        let mut learned = 0;
        if req.learn {
            for e in experiences {
                self.learn_experience(e, &data_origin).await;
                learned += 1;
            }
        }
        self.audit("user", "tick_backtest", json!({ "symbol": req.symbol, "summary": summary, "learned": learned })).await;
        let msg = format!(
            "backtest tick {} terminé: {} ticks, {} transactions hors échantillon, verdict: {}{}",
            req.symbol,
            summary["ticks"],
            summary["validation"]["out_of_sample"]["trades"],
            summary["validation"]["verdict"].as_str().unwrap_or("-"),
            if learned > 0 { format!(", {learned} expériences apprises") } else { String::new() }
        );
        self.tick.last_backtest = Some(summary);
        self.log("info", "backtest", msg.clone());
        Ok(msg)
    }

    pub(crate) async fn load_tick_evidence(&mut self) {
        let symbols: Vec<String> = self.store.load_symbols().await.unwrap_or_default().into_iter().map(|s| s.symbol).collect();
        for sym in &symbols {
            self.load_tick_evidence_for(sym).await;
        }
    }

    /// Out-of-sample tick backtest evidence stored for one instrument.
    pub(crate) async fn load_tick_evidence_for(&mut self, symbol: &str) {
        for s in default_tick_strategies() {
            if let Ok(Some(ev)) = self.store.kv_get::<crate::view::EvidenceView>(&format!("tick_evidence:{}:{symbol}", s.id())).await {
                self.evidence.insert(crate::engine::evidence_key(s.id(), symbol, "TICK"), ev);
            }
        }
    }
}

/// Summary, experiences, and out-of-sample (strategy, trades, wins, net) of a tick backtest.
pub(crate) type TickBacktestOutcome = Result<(serde_json::Value, Vec<Experience>, Vec<(String, u32, u32, f64)>), String>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickBacktestRequest {
    pub symbol: String,
    /// Range in UTC ms (0 = everything archived).
    #[serde(default)]
    pub from_ms: TimestampMs,
    #[serde(default)]
    pub to_ms: TimestampMs,
    /// Empty = every enabled tick strategy.
    #[serde(default)]
    pub strategies: Vec<String>,
    #[serde(default = "default_volume")]
    pub volume: f64,
    #[serde(default = "default_latency")]
    pub latency_ms: i64,
    #[serde(default = "default_folds")]
    pub folds: usize,
    /// Feed the trades to the Fast Learning engine.
    #[serde(default)]
    pub learn: bool,
    /// "broker" for ticks archived from MT5, "synthetic" for simulator ticks.
    #[serde(default = "default_data_origin")]
    pub data_origin: String,
}

/// Closed candles in the form the tick strategies read (secondary context).
pub(crate) fn ctx_bars(c: &[Candle]) -> Vec<aegis_tick::indic::CtxBar> {
    c.iter().map(|c| aegis_tick::indic::CtxBar { open_ts: c.open_ts, open: c.open, high: c.high, low: c.low, close: c.close }).collect()
}

fn default_volume() -> f64 {
    0.01
}
fn default_latency() -> i64 {
    150
}
fn default_folds() -> usize {
    5
}
fn default_data_origin() -> String {
    "broker".into()
}

#[allow(clippy::too_many_arguments)]
fn run_tick_backtest(
    root: &std::path::Path,
    req: &TickBacktestRequest,
    spec: Option<SymbolSpec>,
    rc: &aegis_risk::RiskConfig,
    fcfg: &FeatureConfig,
    fusion_cfg: &FusionConfig,
    exit_cfg: &ExitConfig,
    params: &[(String, serde_json::Value, f64)],
    candles: &HashMap<Timeframe, Vec<Candle>>,
    news: &[(TimestampMs, String)],
) -> TickBacktestOutcome {
    let built: Vec<(Box<dyn TickStrategy>, f64)> = params.iter().filter_map(|(id, p, w)| build_tick_strategy(id, p).ok().map(|s| (s, *w))).collect();
    run_tick_backtest_built(root, req, spec, rc, fcfg, fusion_cfg, exit_cfg, built, candles, news)
}

/// Tick backtest of strategies already built (Quick Lab builds user strategies itself).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_tick_backtest_built(
    root: &std::path::Path,
    req: &TickBacktestRequest,
    spec: Option<SymbolSpec>,
    rc: &aegis_risk::RiskConfig,
    fcfg: &FeatureConfig,
    fusion_cfg: &FusionConfig,
    exit_cfg: &ExitConfig,
    built: Vec<(Box<dyn TickStrategy>, f64)>,
    candles: &HashMap<Timeframe, Vec<Candle>>,
    news: &[(TimestampMs, String)],
) -> TickBacktestOutcome {
    let params: Vec<(String, serde_json::Value, f64)> = built.iter().map(|(s, w)| (s.id().to_string(), s.params(), *w)).collect();
    let params = params.as_slice();
    let spec = spec.ok_or("spécification de l'instrument inconnue (connectez le terminal au moins une fois)")?;
    let lab = TickLab::open(root).map_err(|e| e.to_string())?;
    let to = if req.to_ms > 0 { req.to_ms } else { i64::MAX };
    let mut ticks = lab.read_range(&req.symbol, req.from_ms, to).map_err(|e| e.to_string())?;
    let wanted = if req.data_origin == "synthetic" { Some(TickSource::Simulated) } else { None };
    if let Some(w) = wanted {
        ticks.retain(|t| t.source == w || t.source == TickSource::Live);
    }
    if ticks.len() < 1_000 {
        return Err(format!("{} ticks archivés pour {} sur la période: au moins 1 000 nécessaires", ticks.len(), req.symbol));
    }
    if built.is_empty() {
        return Err("aucune stratégie tick sélectionnée".into());
    }
    let refs: Vec<(&dyn TickStrategy, f64)> = built.iter().map(|(s, w)| (s.as_ref(), *w)).collect();
    let cfg = aegis_tick::backtest::TickBacktestConfig {
        point: spec.point,
        point_value: spec.price_distance_value(spec.point, 1.0),
        volume: req.volume,
        commission_per_lot: rc.commission_per_lot_round_turn,
        slippage_points: rc.expected_slippage_points,
        latency_ms: req.latency_ms,
        exit_intelligence: true,
        max_consecutive_losses: 0,
        max_total_loss: 0.0,
    };
    // Candle context known at time t: closed candles only, cached per minute.
    let cache: std::cell::RefCell<HashMap<i64, MarketContext>> = Default::default();
    let symbol = req.symbol.clone();
    let context = |t: TimestampMs| -> MarketContext {
        let minute = t.div_euclid(60_000);
        if let Some(c) = cache.borrow().get(&minute) {
            return c.clone();
        }
        let mut score = 0.0f64;
        let mut total = 0.0;
        for (tf, w) in [(Timeframe::M1, 0.15), (Timeframe::M5, 0.25), (Timeframe::M15, 0.3), (Timeframe::H1, 0.3)] {
            let Some(all) = candles.get(&tf) else { continue };
            let end = all.partition_point(|c| c.open_ts + tf.millis() <= t);
            let slice = &all[end.saturating_sub(300)..end];
            let r = aegis_market::mtf::read_tf(tf, slice);
            if !r.available {
                continue;
            }
            total += w;
            score += match r.bias.side() {
                Some(Side::Buy) => w,
                Some(Side::Sell) => -w,
                None => 0.0,
            };
        }
        let last_news = news.iter().filter(|(ts, c)| *ts <= t && symbol.contains(c.as_str())).map(|(ts, _)| *ts).max();
        let next_news = news.iter().filter(|(ts, c)| *ts > t && symbol.contains(c.as_str())).map(|(ts, _)| *ts).min();
        let m1 = candles.get(&Timeframe::M1).map(|all| {
            let end = all.partition_point(|c| c.open_ts + Timeframe::M1.millis() <= t);
            ctx_bars(&all[end.saturating_sub(300)..end])
        });
        let ctx = MarketContext {
            bars: std::sync::Arc::new(m1.unwrap_or_default()),
            bars_tf: "M1".into(),
            mtf_bias: if total > 0.0 && score.abs() > 1e-9 { Some((if score > 0.0 { Side::Buy } else { Side::Sell }, (score.abs() / total).min(1.0))) } else { None },
            mtf_summary: "contexte des bougies (historique)".into(),
            news_blocked: last_news.is_some_and(|x| t - x < 30 * 60_000 && t - x >= 0 && t - x < 3 * 60_000) || next_news.is_some_and(|x| x - t < 30 * 60_000),
            minutes_since_major_news: last_news.map(|x| (t - x) as f64 / 60_000.0),
            ..Default::default()
        };
        cache.borrow_mut().insert(minute, ctx.clone());
        ctx
    };
    let started = std::time::Instant::now();
    let full = aegis_tick::backtest::run(&ticks, &refs, fcfg, fusion_cfg, exit_cfg, &cfg, &context);
    let validation = aegis_tick::backtest::validate(&ticks, &refs, fcfg, fusion_cfg, exit_cfg, &cfg, req.folds, &context);
    let elapsed_ms = started.elapsed().as_millis() as u64;
    // OOS per strategy (last 30 %), for the probability evidence.
    let cut_ts = ticks[ticks.len() * 7 / 10].ts_ms;
    let mut per: HashMap<String, (u32, u32, f64)> = HashMap::new();
    for t in full.trades.iter().filter(|t| t.decision_ts >= cut_ts) {
        let e = per.entry(t.strategy_id.clone()).or_default();
        e.0 += 1;
        if t.net > 0.0 {
            e.1 += 1;
        }
        e.2 += t.net;
    }
    let per_strategy: Vec<(String, u32, u32, f64)> = per.into_iter().map(|(k, (n, w, net))| (k, n, w, net)).collect();
    let experiences: Vec<Experience> = full
        .trades
        .iter()
        .map(|t| Experience {
            id: format!("bt-{}-{}-{}", req.symbol, t.strategy_id, t.decision_ts),
            ts_ms: t.exit_ts,
            symbol: req.symbol.clone(),
            strategy_id: t.strategy_id.clone(),
            side: t.side,
            origin: "backtest".into(),
            features: t.features.clone(),
            context_alignment: 0.0,
            news_state: String::new(),
            expected_net: 0.0,
            net: t.net,
            gross: t.gross,
            costs: t.commission,
            slippage_points: cfg.slippage_points,
            mfe_points: t.mfe_points,
            mae_points: t.mae_points,
            hold_ms: t.exit_ts - t.entry_ts,
            exit_reason: t.exit_reason.clone(),
        })
        .collect();
    let summary = json!({
        "symbol": req.symbol,
        "data_origin": req.data_origin,
        "ticks": ticks.len(),
        "from_ms": full.from_ms,
        "to_ms": full.to_ms,
        "elapsed_ms": elapsed_ms,
        "config": cfg,
        "strategies": params.iter().map(|(i, p, w)| json!({ "id": i, "params": p, "weight": w })).collect::<Vec<_>>(),
        "metrics": full.metrics,
        "by_strategy": full.by_strategy,
        "by_hour": full.by_hour,
        "by_exit": full.by_exit,
        "equity": full.equity.iter().step_by((full.equity.len() / 400).max(1)).collect::<Vec<_>>(),
        "trades": full.trades.iter().rev().take(200).map(|t| json!({ "strategy": t.strategy_id, "side": t.side, "entry_ts": t.entry_ts, "exit_ts": t.exit_ts, "entry": t.entry, "exit": t.exit, "net": t.net, "exit_reason": t.exit_reason })).collect::<Vec<_>>(),
        "validation": validation,
        "warning": "Résultat de recherche sur historique: ce n'est pas une performance future.",
    });
    Ok((summary, experiences, per_strategy))
}
