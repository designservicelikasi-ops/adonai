//! STRATEGY STUDIO — the strategies the user works with, inside the engine.
//!
//! * **Definitions**: the named V1–V6 and the user's strategies (rule strategies or
//!   variants of a named one), versioned (every save is a new version, the history is
//!   kept), archivable, duplicable, exportable/importable as JSON, with rollback to any
//!   earlier version (rollback creates a NEW version: nothing is rewritten).
//! * **Manual launches**: the user picks a strategy and launches it on symbols in
//!   FORWARD (signals + simulated trades, no order), DEMO (real orders on a demo account)
//!   or REAL (real orders on a real account, explicit confirmation naming the account,
//!   the strategy, the symbols and the parameters). A launch is never refused because the
//!   strategy is not Champion or not validated; the technical checks, the configured limits,
//!   the Risk Guardian and the emergency stop still apply. A launch is recorded, can be
//!   paused (the strategy keeps being evaluated, nothing is sent) and stopped (revoked).
//! * **Runners**: each launched strategy is evaluated on its own on every tick of its
//!   symbols (at most once per `tick.fusion.min_interval_ms`), and every evaluation ends
//!   in one explained state: BUY, SELL, WAIT, NO TRADE, DATA INVALID or RISK BLOCKED.
//! * **Quick Lab**: technical validation, logic check, quick backtest on archived ticks,
//!   analysis on the current ticks, then forward / demo / manual launch.

use crate::decide::{EntrySource, LaunchRef, TickEntry};
use crate::engine::Engine;
use aegis_strategy::{SignalIntent, StrategyStage};
use aegis_tick::fusion::{self, DecisionAction, FusionConfig};
use aegis_tick::named;
use aegis_tick::rules;
use aegis_tick::strategies::{build_tick_strategy, TickSignal, TickStrategy};
use aegis_tick::{MarketContext, TickFeatures};
use aegis_types::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};

const MAX_HISTORY: usize = 50;
const MAX_LAUNCHES_KEPT: usize = 200;

// ------------------------------------------------------------------ types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchKind {
    /// Signals and SIMULATED trades on live ticks: no order is ever sent.
    Forward,
    /// Real orders on a DEMO account (DEMO autonomy granted for the launch if needed).
    Demo,
    /// Real orders on a REAL account (explicit confirmation, time-limited LIVE autonomy).
    Real,
}

impl LaunchKind {
    pub fn label(self) -> &'static str {
        match self {
            LaunchKind::Forward => "FORWARD TEST (simulation)",
            LaunchKind::Demo => "COMPTE DÉMO",
            LaunchKind::Real => "COMPTE RÉEL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefVersion {
    pub version: u32,
    pub ts_ms: TimestampMs,
    pub author: String,
    pub note: String,
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyDef {
    pub id: String,
    pub name: String,
    /// "named" (V1–V6), "rules" (user rule strategy) or "variant" (user copy of a named one).
    pub kind: String,
    /// For a variant: the named strategy it is built from.
    #[serde(default)]
    pub base: Option<String>,
    pub description: String,
    pub version: u32,
    pub params: Value,
    pub archived: bool,
    pub created_ms: TimestampMs,
    pub updated_ms: TimestampMs,
    pub history: Vec<DefVersion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    pub launch_id: String,
    pub strategy_id: String,
    pub strategy_name: String,
    pub version: u32,
    pub kind: LaunchKind,
    pub symbols: Vec<String>,
    /// Parameters at launch time (a later edit of the strategy does not change a running
    /// launch: it must be stopped and launched again).
    pub params: Value,
    pub account_login: Option<i64>,
    pub account_server: Option<String>,
    pub created_ms: TimestampMs,
    pub created_by: String,
    pub note: String,
    /// The probability threshold / expected-net checks block (off by default).
    pub probability_gate: bool,
    /// HIGH RISK: the strategy places no individual stop (emergency stop kept).
    pub no_individual_stop: bool,
    pub active: bool,
    pub paused: bool,
    pub stopped_ms: Option<TimestampMs>,
    pub stop_reason: Option<String>,
    /// Autonomy grant created by this launch (revoked when the last launch using it stops).
    pub grant_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SignalState {
    Buy,
    Sell,
    Wait,
    NoTrade,
    DataInvalid,
    RiskBlocked,
}

impl SignalState {
    pub fn label(self) -> &'static str {
        match self {
            SignalState::Buy => "BUY",
            SignalState::Sell => "SELL",
            SignalState::Wait => "WAIT",
            SignalState::NoTrade => "NO TRADE",
            SignalState::DataInvalid => "DATA INVALID",
            SignalState::RiskBlocked => "RISK BLOCKED",
        }
    }
}

/// One explained evaluation of a launched strategy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudioSignal {
    pub ts_ms: TimestampMs,
    pub launch_id: String,
    pub kind: LaunchKind,
    pub symbol: String,
    pub strategy_id: String,
    pub version: u32,
    pub state: SignalState,
    pub side: Option<Side>,
    /// Reference price (ask for BUY, bid for SELL, mid otherwise).
    pub price: f64,
    pub spread_points: f64,
    /// Candle regime (secondary context).
    pub regime: String,
    /// Tick data quality ("ok", "dégradée", activity).
    pub data_quality: String,
    /// Internal score of the strategy in [0, 1]. NOT a probability.
    pub score: Option<f64>,
    /// Conditions detected / indicators used, with their values.
    pub evidence: Vec<(String, f64)>,
    pub reasons: Vec<String>,
    pub rejections: Vec<String>,
    pub invalidation: String,
    pub tp_points: f64,
    pub sl_points: f64,
    pub decision_id: Option<String>,
    pub order_cid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperTrade {
    pub launch_id: String,
    pub symbol: String,
    pub side: Side,
    pub entry: f64,
    pub exit: f64,
    pub entry_ms: TimestampMs,
    pub exit_ms: TimestampMs,
    /// Points after spread (paid at entry by using ask/bid) and estimated commission/slippage.
    pub net_points: f64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PaperPos {
    pub side: Side,
    pub entry: f64,
    pub tp: f64,
    pub sl: f64,
    pub opened_ms: TimestampMs,
    pub cost_points: f64,
    pub point: f64,
}

/// Forward-test (SIMULATION) results of one launch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ForwardResult {
    pub trades: u32,
    pub wins: u32,
    pub net_points: f64,
    pub last: Vec<PaperTrade>,
}

pub(crate) struct Runner {
    pub strategy: Box<dyn TickStrategy>,
    pub last_eval_ms: TimestampMs,
    pub last_entry_ms: TimestampMs,
    pub last: Option<StudioSignal>,
    pub last_choice: Option<String>,
    pub paper: Option<PaperPos>,
    /// Time of the last evaluation added to the history (WAIT is kept at most every 5 s).
    pub last_kept_ms: TimestampMs,
}

#[derive(Default)]
pub(crate) struct Studio {
    pub defs: BTreeMap<String, StrategyDef>,
    pub launches: Vec<Launch>,
    pub runners: HashMap<(String, String), Runner>,
    pub signals: VecDeque<StudioSignal>,
    pub forward: HashMap<String, ForwardResult>,
    /// Closed trades per strategy (net, account currency) for V6's "recent results".
    pub recent: HashMap<String, VecDeque<f64>>,
    pub quicklab: Option<Value>,
    pub quicklab_running: bool,
    pub counts: HashMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StudioView {
    pub definitions: Vec<StrategyDef>,
    pub launches: Vec<Launch>,
    pub signals: Vec<StudioSignal>,
    /// Last evaluation per (launch, symbol).
    pub runners: Vec<Value>,
    pub forward: BTreeMap<String, ForwardResult>,
    pub catalog: Vec<rules::MeasureInfo>,
    pub quicklab: Option<Value>,
    pub quicklab_running: bool,
    /// Signal states counted since start.
    pub counts: BTreeMap<String, u64>,
    pub recent: BTreeMap<String, (u32, f64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickLabRequest {
    /// A saved strategy…
    #[serde(default)]
    pub id: Option<String>,
    /// …or an unsaved one: rules (`params` = RuleSpec) or a named base with parameters.
    #[serde(default)]
    pub params: Option<Value>,
    #[serde(default)]
    pub base: Option<String>,
    pub symbol: String,
    /// Archived history to replay, hours back from now (0 = everything archived).
    #[serde(default)]
    pub hours: i64,
    /// "broker" (ticks archived from MT5) or "synthetic" (simulator ticks).
    #[serde(default = "default_origin")]
    pub data_origin: String,
}

fn default_origin() -> String {
    "broker".into()
}

// ------------------------------------------------------------------ building

/// A user copy of a named strategy: same code, its own id, name and parameters.
struct Variant {
    id: String,
    name: String,
    inner: Box<dyn TickStrategy>,
}

impl TickStrategy for Variant {
    fn id(&self) -> &str {
        &self.id
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn description(&self) -> &str {
        self.inner.description()
    }
    fn params(&self) -> Value {
        self.inner.params()
    }
    fn set_params(&mut self, v: &Value) -> Result<(), String> {
        self.inner.set_params(v)
    }
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        self.inner.evaluate(f, ctx).map(|mut s| {
            s.strategy_id = self.id.clone();
            s
        })
    }
    fn no_individual_stop(&self) -> bool {
        self.inner.no_individual_stop()
    }
    fn diagnostics(&self) -> Option<Value> {
        self.inner.diagnostics()
    }
    fn wait_reason(&self, symbol: &str) -> Option<String> {
        self.inner.wait_reason(symbol)
    }
    fn feedback(&self, v: &Value) {
        self.inner.feedback(v)
    }
}

/// Build a strategy from a definition's parts.
pub(crate) fn build(id: &str, name: &str, base: Option<&str>, params: &Value) -> Result<Box<dyn TickStrategy>, String> {
    match base {
        Some(b) => {
            let inner = build_tick_strategy(b, params)?;
            Ok(Box::new(Variant { id: id.to_string(), name: name.to_string(), inner }))
        }
        None => build_tick_strategy(id, params),
    }
}

fn build_def(d: &StrategyDef) -> Result<Box<dyn TickStrategy>, String> {
    build(&d.id, &d.name, d.base.as_deref(), &d.params)
}

/// Fusion settings for ONE launched strategy: no consensus score and no candle veto (the
/// strategy has its own logic), the cost coverage and spread checks stay.
pub(crate) fn launch_fusion(base: &FusionConfig) -> FusionConfig {
    FusionConfig { min_score: 0.0, max_opposition: 1.0, mtf_veto_strength: 1.01, ..base.clone() }
}

fn slug(name: &str) -> String {
    let n = aegis_tick::nl::normalize(name);
    let mut s: String = n.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches('_').chars().take(32).collect::<String>();
    if s.is_empty() {
        "strategie".into()
    } else {
        s
    }
}

fn named_def(s: &dyn TickStrategy, now: TimestampMs) -> StrategyDef {
    StrategyDef {
        id: s.id().to_string(),
        name: s.name().to_string(),
        kind: "named".into(),
        base: None,
        description: s.description().to_string(),
        version: 1,
        params: s.params(),
        archived: false,
        created_ms: now,
        updated_ms: now,
        history: vec![DefVersion { version: 1, ts_ms: now, author: "aegis".into(), note: "paramètres par défaut".into(), params: s.params() }],
    }
}

// ------------------------------------------------------------------ engine

impl Engine {
    pub(crate) async fn load_studio(&mut self) {
        let now = now_ms();
        let mut defs: BTreeMap<String, StrategyDef> = self.store.kv_get("studio_defs").await.ok().flatten().unwrap_or_default();
        for s in named::named_strategies() {
            defs.entry(s.id().to_string()).or_insert_with(|| named_def(s.as_ref(), now));
        }
        // A stored definition that no longer builds (e.g. written by a newer version) is
        // kept but archived, with the reason in the log.
        let broken: Vec<(String, String)> = defs.values().filter_map(|d| build_def(d).err().map(|e| (d.id.clone(), e))).collect();
        for (id, e) in broken {
            if let Some(d) = defs.get_mut(&id) {
                d.archived = true;
            }
            self.log("warn", "studio", format!("stratégie {id} illisible, archivée: {e}"));
        }
        let ids: Vec<String> = defs.keys().cloned().collect();
        self.studio.defs = defs;
        for id in ids {
            self.studio_register(&id).await;
        }
        self.studio.launches = self.store.kv_get("studio_launches").await.ok().flatten().unwrap_or_default();
        self.studio.forward = self.store.kv_get("studio_forward").await.ok().flatten().unwrap_or_default();
        let active = self.studio.launches.iter().filter(|l| l.active).count();
        if active > 0 {
            self.log("info", "studio", format!("{active} lancement(s) actif(s) restauré(s): les ordres ne reprennent qu'avec une autorisation valide pour le compte connecté"));
        }
        self.persist_studio_defs().await;
    }

    /// The decisions table references the strategies table: every Studio strategy has a row
    /// (stage "research": the Studio never reads the stage, a launch is the user's decision).
    async fn studio_register(&mut self, id: &str) {
        let Some(d) = self.studio.defs.get(id) else { return };
        let row = aegis_data::StrategyRow { strategy_id: d.id.clone(), name: d.name.clone(), stage: "research".into(), enabled: true, config: d.params.clone() };
        if let Err(e) = self.store.upsert_strategy(&row).await {
            self.db_failed(&e.to_string());
        }
    }

    async fn persist_studio_defs(&mut self) {
        if let Err(e) = self.store.kv_set("studio_defs", &self.studio.defs).await {
            self.db_failed(&e.to_string());
        }
    }

    async fn persist_launches(&mut self) {
        let n = self.studio.launches.len();
        if n > MAX_LAUNCHES_KEPT {
            // Drop the oldest stopped launches only.
            let mut excess = n - MAX_LAUNCHES_KEPT;
            self.studio.launches.retain(|l| {
                if excess > 0 && !l.active {
                    excess -= 1;
                    false
                } else {
                    true
                }
            });
        }
        if let Err(e) = self.store.kv_set("studio_launches", &self.studio.launches).await {
            self.db_failed(&e.to_string());
        }
    }

    // -------------------------------------------------------------- definitions

    /// Save a strategy: new user strategy (no id), or a new version of an existing one.
    pub(crate) async fn cmd_strategy_save(&mut self, id: Option<String>, name: Option<String>, base: Option<String>, params: Value, note: String, author: &str) -> Result<String, String> {
        let now = now_ms();
        let (id, is_new) = match id.filter(|s| !s.trim().is_empty()) {
            Some(id) => (id, false),
            None => {
                let n = name.clone().unwrap_or_else(|| params.get("name").and_then(Value::as_str).unwrap_or("strategie").to_string());
                let mut id = format!("custom_{}", slug(&n));
                let mut k = 2;
                while self.studio.defs.contains_key(&id) {
                    id = format!("custom_{}_{k}", slug(&n));
                    k += 1;
                }
                (id, true)
            }
        };
        if is_new {
            if let Some(b) = &base {
                if !named::named_strategies().iter().any(|s| s.id() == b) {
                    return Err(format!("base inconnue: {b} (une variante part de V1 à V6)"));
                }
            }
            let name = name.unwrap_or_else(|| params.get("name").and_then(Value::as_str).unwrap_or("Stratégie personnelle").to_string());
            let s = build(&id, &name, base.as_deref(), &params)?;
            let d = StrategyDef {
                id: id.clone(),
                name: name.clone(),
                kind: if base.is_some() { "variant".into() } else { "rules".into() },
                base,
                description: s.description().to_string(),
                version: 1,
                params: s.params(),
                archived: false,
                created_ms: now,
                updated_ms: now,
                history: vec![DefVersion { version: 1, ts_ms: now, author: author.into(), note: if note.is_empty() { "création".into() } else { note.clone() }, params: s.params() }],
            };
            self.studio.defs.insert(id.clone(), d);
            self.persist_studio_defs().await;
            self.studio_register(&id).await;
            self.audit(author, "strategy_created", json!({ "id": id, "name": name, "params": s.params() })).await;
            self.log("info", "studio", format!("stratégie {id} « {name} » créée (version 1)"));
            return Ok(format!("stratégie {id} créée (version 1)"));
        }
        let Some(d) = self.studio.defs.get(&id).cloned() else { return Err(format!("stratégie {id} introuvable")) };
        let name = name.unwrap_or_else(|| d.name.clone());
        let s = build(&id, &name, d.base.as_deref(), &params)?;
        let new_params = s.params();
        if new_params == d.params && name == d.name {
            return Ok(format!("{id}: aucun changement (version {} conservée)", d.version));
        }
        let before = d.params.clone();
        let mut d = d;
        d.version += 1;
        d.params = new_params.clone();
        d.name = name;
        d.updated_ms = now;
        d.history.push(DefVersion { version: d.version, ts_ms: now, author: author.into(), note: if note.is_empty() { "modification".into() } else { note }, params: new_params.clone() });
        if d.history.len() > MAX_HISTORY {
            let drop = d.history.len() - MAX_HISTORY;
            d.history.drain(..drop);
        }
        let v = d.version;
        self.studio.defs.insert(id.clone(), d);
        self.persist_studio_defs().await;
        self.studio_register(&id).await;
        self.audit(author, "strategy_version", json!({ "id": id, "version": v, "before": before, "after": new_params })).await;
        let running = self.studio.launches.iter().filter(|l| l.active && l.strategy_id == id).count();
        self.log("info", "studio", format!("stratégie {id}: version {v} enregistrée{}", if running > 0 { format!(" — {running} lancement(s) actif(s) gardent la version lancée (relancez pour appliquer)") } else { String::new() }));
        Ok(format!("{id}: version {v} enregistrée{}", if running > 0 { " (les lancements actifs ne sont pas modifiés)" } else { "" }))
    }

    pub(crate) async fn cmd_strategy_duplicate(&mut self, id: &str, name: Option<String>) -> Result<String, String> {
        let d = self.studio.defs.get(id).cloned().ok_or_else(|| format!("stratégie {id} introuvable"))?;
        let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("{} (copie)", d.name));
        let base = match d.kind.as_str() {
            "named" => Some(d.id.clone()),
            "variant" => d.base.clone(),
            _ => None,
        };
        let mut params = d.params.clone();
        if base.is_none() {
            params["name"] = json!(name);
        }
        self.cmd_strategy_save(None, Some(name), base, params, format!("copie de {id} v{}", d.version), "user").await
    }

    pub(crate) async fn cmd_strategy_archive(&mut self, id: &str, archived: bool) -> Result<String, String> {
        if archived && self.studio.launches.iter().any(|l| l.active && l.strategy_id == id) {
            return Err(format!("{id} a un lancement actif: arrêtez-le avant d'archiver"));
        }
        let d = self.studio.defs.get_mut(id).ok_or_else(|| format!("stratégie {id} introuvable"))?;
        if !archived {
            build_def(d)?;
        }
        d.archived = archived;
        d.updated_ms = now_ms();
        self.persist_studio_defs().await;
        self.audit("user", if archived { "strategy_archived" } else { "strategy_restored" }, json!({ "id": id })).await;
        Ok(format!("{id} {}", if archived { "archivée" } else { "désarchivée" }))
    }

    pub(crate) async fn cmd_strategy_rollback(&mut self, id: &str, version: u32) -> Result<String, String> {
        let d = self.studio.defs.get(id).cloned().ok_or_else(|| format!("stratégie {id} introuvable"))?;
        let old = d.history.iter().find(|h| h.version == version).cloned().ok_or_else(|| format!("{id}: version {version} absente de l'historique"))?;
        self.cmd_strategy_save(Some(id.to_string()), None, None, old.params, format!("retour à la version {version}"), "user").await
    }

    pub(crate) fn cmd_strategy_export(&self, id: &str) -> Result<String, String> {
        let d = self.studio.defs.get(id).ok_or_else(|| format!("stratégie {id} introuvable"))?;
        let doc = json!({
            "format": "aegis-strategy",
            "format_version": 1,
            "exported_ms": now_ms(),
            "engine_version": env!("CARGO_PKG_VERSION"),
            "id": d.id,
            "name": d.name,
            "kind": d.kind,
            "base": d.base,
            "version": d.version,
            "params": d.params,
        });
        serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())
    }

    pub(crate) async fn cmd_strategy_import(&mut self, data: Value) -> Result<String, String> {
        if data.get("format").and_then(Value::as_str) != Some("aegis-strategy") {
            return Err("fichier non reconnu (format « aegis-strategy » attendu)".into());
        }
        let name = data.get("name").and_then(Value::as_str).unwrap_or("Stratégie importée").to_string();
        let params = data.get("params").cloned().ok_or("paramètres absents")?;
        let base = match data.get("kind").and_then(Value::as_str) {
            Some("named") => data.get("id").and_then(Value::as_str).map(String::from),
            Some("variant") => data.get("base").and_then(Value::as_str).map(String::from),
            Some("rules") => None,
            _ => return Err("type de stratégie inconnu".into()),
        };
        // Always imported as a new user strategy (an import never overwrites anything).
        self.cmd_strategy_save(None, Some(format!("{name} (importée)")), base, params, "importée".into(), "user").await
    }

    pub(crate) fn cmd_strategy_from_text(&self, text: &str) -> Result<String, String> {
        if text.trim().is_empty() {
            return Err("décrivez la stratégie en une ou plusieurs phrases".into());
        }
        let p = aegis_tick::nl::parse_strategy(text);
        let lint = p.spec.lint();
        serde_json::to_string(&json!({ "proposal": p, "lint": lint, "note": "Proposition à vérifier: rien n'est enregistré tant que vous ne l'enregistrez pas." })).map_err(|e| e.to_string())
    }

    // -------------------------------------------------------------- launches

    /// What a launch would do, shown before confirmation (and the phrase REAL needs).
    pub(crate) fn launch_preview(&self, id: &str, kind: LaunchKind, symbols: &[String]) -> Result<Value, String> {
        let d = self.studio.defs.get(id).ok_or_else(|| format!("stratégie {id} introuvable"))?;
        let s = build_def(d)?;
        let a = self.account.as_ref();
        let rc = self.risk.config();
        let mut warnings: Vec<String> = Vec::new();
        if s.no_individual_stop() {
            warnings.push("RISQUE ÉLEVÉ: stratégie sans stop-loss individuel (le stop d'urgence du Risk Guardian reste posé chez le broker)".into());
        }
        if kind != LaunchKind::Forward && d.kind != "named" {
            warnings.push("stratégie personnelle: testez-la d'abord dans Quick Lab (rien ne l'impose)".into());
        }
        if kind == LaunchKind::Real {
            warnings.push("ordres RÉELS: une limite logicielle ne garantit pas un plafond exact de pertes (gap, slippage, déconnexion)".into());
        }
        Ok(json!({
            "strategy": { "id": d.id, "name": d.name, "version": d.version, "kind": d.kind, "params": d.params, "no_individual_stop": s.no_individual_stop() },
            "launch_kind": kind,
            "launch_label": kind.label(),
            "symbols": symbols,
            "account": a.map(|a| json!({ "login": a.login, "server": a.server, "currency": a.currency, "balance": a.balance, "equity": a.equity, "trade_mode": a.trade_mode.as_str() })),
            "terminal": self.terminal().map(|t| format!("{t:?}")),
            "mode": self.mode.label(),
            "risk": { "risk_per_trade_pct": rc.risk_per_trade_pct, "max_daily_loss_pct": rc.max_daily_loss_pct, "max_open_positions": rc.max_open_positions, "max_spread_points": rc.max_spread_points, "max_lots_per_trade": rc.max_lots_per_trade },
            "confirmation_required": kind == LaunchKind::Real,
            "confirmation_phrase": if kind == LaunchKind::Real { a.map(|a| format!("{} {}", a.login, aegis_autonomy::LIVE_GRANT_PHRASE)) } else { None },
            "warnings": warnings,
        }))
    }

    /// Checks of a launch request and the autonomy grant it needs, if any. The grant itself
    /// is created by the user command handler only (architecture rule: no other path, the
    /// assistant included, can obtain one).
    pub(crate) fn launch_grant_needed(&self, launch_id: &str, id: &str, kind: LaunchKind, symbols: &[String], confirmation: &str, duration_minutes: Option<i64>) -> Result<Option<aegis_autonomy::GrantRequest>, String> {
        match kind {
            LaunchKind::Forward => Ok(None),
            LaunchKind::Demo => {
                let a = self.account.as_ref().ok_or("aucun compte connecté")?;
                let sim = self.terminal() == Some(TerminalKind::Simulator);
                if a.trade_mode == AccountTradeMode::Real && !sim {
                    return Err("le compte connecté est un compte RÉEL: choisissez « compte réel » (confirmation explicite)".into());
                }
                match self.mode {
                    Mode::LiveAuto => Err("mode LIVE AUTO actif: impossible de lancer en démo".into()),
                    Mode::DemoAuto => Ok(None),
                    Mode::Monitor => Ok(Some(aegis_autonomy::GrantRequest {
                        profile: aegis_autonomy::Profile::DemoFullAutonomy,
                        duration_ms: duration_minutes.filter(|m| *m > 0).map(|m| m * 60_000),
                        persist_across_restart: true,
                        note: format!("lancement manuel {launch_id} de {id}"),
                    })),
                }
            }
            LaunchKind::Real => {
                let a = self.account.as_ref().ok_or("aucun compte connecté")?;
                if a.trade_mode != AccountTradeMode::Real || self.terminal() != Some(TerminalKind::Mt5) {
                    return Err("le lancement réel exige un vrai compte MT5 RÉEL connecté".into());
                }
                let expected = format!("{} {}", a.login, aegis_autonomy::LIVE_GRANT_PHRASE);
                if confirmation.trim() != expected {
                    return Err(format!("confirmation incorrecte: saisissez exactement « {expected} »"));
                }
                if self.mode == Mode::LiveAuto {
                    return Ok(None);
                }
                let minutes = duration_minutes.filter(|m| *m > 0).ok_or("un lancement réel a toujours une durée (minutes)")?;
                Ok(Some(aegis_autonomy::GrantRequest {
                    profile: aegis_autonomy::Profile::LiveAuthorizedAutonomy,
                    duration_ms: Some(minutes * 60_000),
                    persist_across_restart: false,
                    note: format!("lancement manuel {launch_id} de {id} sur {}", symbols.join(", ")),
                }))
            }
        }
    }

    /// Validate a launch request (strategy, symbols, no duplicate, emergency stop).
    pub(crate) fn launch_check(&self, id: &str, kind: LaunchKind, symbols: Vec<String>) -> Result<Vec<String>, String> {
        let d = self.studio.defs.get(id).ok_or_else(|| format!("stratégie {id} introuvable"))?;
        if d.archived {
            return Err(format!("{id} est archivée: désarchivez-la pour la lancer"));
        }
        build_def(d)?;
        let mut symbols: Vec<String> = symbols.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        symbols.sort();
        symbols.dedup();
        if symbols.is_empty() || symbols.len() > 20 {
            return Err("choisissez de 1 à 20 instruments".into());
        }
        for sym in &symbols {
            if !self.specs.contains_key(sym) && !self.tick.symbols.contains_key(sym) {
                return Err(format!("instrument {sym} inconnu du terminal connecté"));
            }
        }
        if let Some(l) = self.studio.launches.iter().find(|l| l.active && l.strategy_id == id && l.kind == kind && l.symbols.iter().any(|x| symbols.contains(x))) {
            return Err(format!("{id} est déjà lancée en {} sur {} (lancement {})", kind.label(), l.symbols.join(", "), l.launch_id));
        }
        if self.risk.kill_state().active && kind != LaunchKind::Forward {
            return Err("arrêt d'urgence actif: réinitialisez-le d'abord".into());
        }
        Ok(symbols)
    }

    /// Record a launch. For DEMO / REAL the matching autonomy must already be active (the
    /// user command handler grants it before calling this when needed).
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn cmd_launch(&mut self, launch_id: Option<String>, id: &str, kind: LaunchKind, symbols: Vec<String>, probability_gate: bool, note: String, by: &str) -> Result<String, String> {
        let symbols = self.launch_check(id, kind, symbols)?;
        let d = self.studio.defs.get(id).cloned().ok_or_else(|| format!("stratégie {id} introuvable"))?;
        let s = build_def(&d)?;
        let launch_id = launch_id.unwrap_or_else(|| new_id("launch"));
        self.studio_register(id).await;
        let grant_id = match kind {
            LaunchKind::Forward => None,
            LaunchKind::Demo => {
                let a = self.account.as_ref().ok_or("aucun compte connecté")?;
                if a.trade_mode == AccountTradeMode::Real && self.terminal() != Some(TerminalKind::Simulator) {
                    return Err("le compte connecté est un compte RÉEL".into());
                }
                if self.mode != Mode::DemoAuto {
                    return Err("aucune autorisation DÉMO active: lancez depuis le dialogue de lancement (il demande l'autorisation)".into());
                }
                self.commander.active_grant().map(|g| g.grant_id.clone())
            }
            LaunchKind::Real => {
                let a = self.account.as_ref().ok_or("aucun compte connecté")?;
                if a.trade_mode != AccountTradeMode::Real || self.mode != Mode::LiveAuto {
                    return Err("aucune autorisation RÉELLE active pour le compte réel connecté".into());
                }
                self.commander.active_grant().map(|g| g.grant_id.clone())
            }
        };
        let l = Launch {
            launch_id: launch_id.clone(),
            strategy_id: id.to_string(),
            strategy_name: d.name.clone(),
            version: d.version,
            kind,
            symbols: symbols.clone(),
            params: d.params.clone(),
            account_login: self.account.as_ref().map(|a| a.login).filter(|_| kind != LaunchKind::Forward),
            account_server: self.account.as_ref().map(|a| a.server.clone()).filter(|_| kind != LaunchKind::Forward),
            created_ms: now_ms(),
            created_by: by.into(),
            note,
            probability_gate,
            no_individual_stop: s.no_individual_stop(),
            active: true,
            paused: false,
            stopped_ms: None,
            stop_reason: None,
            grant_id,
        };
        self.audit(by, "strategy_launched", serde_json::to_value(&l).unwrap_or_default()).await;
        self.studio.launches.push(l);
        self.persist_launches().await;
        let msg = format!("{} v{} lancée en {} sur {} (lancement {launch_id}){}", d.name, d.version, kind.label(), symbols.join(", "), if s.no_individual_stop() { " — RISQUE ÉLEVÉ: sans stop-loss individuel" } else { "" });
        self.alert("info", "studio", msg.clone());
        self.log("warn", "studio", msg.clone());
        Ok(msg)
    }

    pub(crate) async fn cmd_launch_pause(&mut self, launch_id: &str, paused: bool) -> Result<String, String> {
        let l = self.studio.launches.iter_mut().find(|l| l.launch_id == launch_id && l.active).ok_or_else(|| format!("lancement actif {launch_id} introuvable"))?;
        l.paused = paused;
        let txt = format!("{} ({}) {}", l.strategy_name, launch_id, if paused { "suspendue: évaluée mais aucune nouvelle entrée; positions ouvertes toujours gérées" } else { "reprise" });
        self.audit("user", if paused { "launch_paused" } else { "launch_resumed" }, json!({ "launch_id": launch_id })).await;
        self.persist_launches().await;
        self.alert("info", "studio", format!("stratégie {txt}"));
        Ok(txt)
    }

    /// Stop (revoke) a launch. Open positions are NOT closed: they stay managed (exit
    /// intelligence, broker stops, Risk Guardian) and can be closed from Positions.
    pub(crate) async fn cmd_launch_stop(&mut self, launch_id: &str, reason: &str, by: &str) -> Result<String, String> {
        let now = now_ms();
        let Some(l) = self.studio.launches.iter_mut().find(|l| l.launch_id == launch_id && l.active) else {
            return Err(format!("lancement actif {launch_id} introuvable"));
        };
        l.active = false;
        l.stopped_ms = Some(now);
        l.stop_reason = Some(if reason.trim().is_empty() { "arrêt demandé".into() } else { reason.to_string() });
        let l = l.clone();
        self.studio.runners.retain(|(lid, _), _| lid != launch_id);
        self.audit(by, "launch_stopped", json!({ "launch_id": launch_id, "reason": l.stop_reason })).await;
        self.persist_launches().await;
        let mut msg = format!("lancement {launch_id} ({}) arrêté: plus aucune nouvelle entrée; positions ouvertes toujours gérées", l.strategy_name);
        // The autonomy the launch created ends with the last launch that uses it.
        if let Some(g) = &l.grant_id {
            let still_used = self.studio.launches.iter().any(|x| x.active && x.grant_id.as_ref() == Some(g));
            let created_here = self.commander.active_grant().is_some_and(|a| &a.grant_id == g && a.note.contains("lancement manuel"));
            if !still_used && created_here {
                self.revoke_autonomy(by, &format!("fin du lancement {launch_id}")).await;
                msg.push_str(" — autorisation du lancement révoquée, mode MONITOR");
            }
        }
        self.alert("info", "studio", msg.clone());
        Ok(msg)
    }

    /// Emergency stop / account change: every launch that sends orders is paused.
    pub(crate) async fn studio_pause_all(&mut self, reason: &str) {
        let mut n = 0;
        for l in self.studio.launches.iter_mut().filter(|l| l.active && !l.paused && l.kind != LaunchKind::Forward) {
            l.paused = true;
            n += 1;
        }
        if n > 0 {
            self.persist_launches().await;
            self.log("warn", "studio", format!("{n} lancement(s) suspendu(s): {reason} — reprise uniquement par l'utilisateur"));
        }
    }

    // -------------------------------------------------------------- runners

    pub(crate) async fn studio_on_tick(&mut self, symbol: &str, f: &TickFeatures, now: TimestampMs) {
        self.studio_paper_exits(symbol, f, now).await;
        let launches: Vec<Launch> = self.studio.launches.iter().filter(|l| l.active && l.symbols.iter().any(|s| s == symbol)).cloned().collect();
        if launches.is_empty() {
            return;
        }
        let interval = self.cfg.tick.fusion.min_interval_ms.max(200);
        let recent = self.studio_recent_value();
        for l in launches {
            let key = (l.launch_id.clone(), symbol.to_string());
            if !self.studio.runners.contains_key(&key) {
                let d = self.studio.defs.get(&l.strategy_id);
                match build(&l.strategy_id, &l.strategy_name, d.and_then(|d| d.base.as_deref()), &l.params) {
                    Ok(s) => {
                        self.studio.runners.insert(key.clone(), Runner { strategy: s, last_eval_ms: 0, last_entry_ms: 0, last: None, last_choice: None, paper: None, last_kept_ms: 0 });
                    }
                    Err(e) => {
                        self.log("error", "studio", format!("lancement {}: stratégie impossible à construire ({e}): arrêté", l.launch_id));
                        let _ = self.cmd_launch_stop(&l.launch_id, &format!("stratégie illisible: {e}"), "engine").await;
                        continue;
                    }
                }
            }
            let Some(r) = self.studio.runners.get_mut(&key) else { continue };
            if f.ts_ms - r.last_eval_ms < interval {
                continue;
            }
            r.last_eval_ms = f.ts_ms;
            r.strategy.feedback(&recent);
            self.studio_evaluate(&l, symbol, f, now).await;
        }
    }

    fn studio_recent_value(&self) -> Value {
        let m: BTreeMap<&String, (u32, f64)> = self.studio.recent.iter().map(|(k, v)| (k, (v.len() as u32, v.iter().sum::<f64>()))).collect();
        json!(m)
    }

    fn studio_record(&mut self, mut sig: StudioSignal) {
        *self.studio.counts.entry(sig.state.label().to_string()).or_default() += 1;
        sig.reasons.dedup();
        let key = (sig.launch_id.clone(), sig.symbol.clone());
        // Every non-WAIT evaluation goes to the history; WAIT at most every 5 s per runner
        // (readable history). The runner always shows its latest evaluation.
        let keep = match self.studio.runners.get_mut(&key) {
            Some(r) => {
                let keep = sig.state != SignalState::Wait || r.last.as_ref().is_none_or(|p| p.state != SignalState::Wait) || sig.ts_ms - r.last_kept_ms >= 5_000;
                if keep {
                    r.last_kept_ms = sig.ts_ms;
                }
                r.last = Some(sig.clone());
                keep
            }
            None => true,
        };
        if keep {
            self.studio.signals.push_back(sig);
            while self.studio.signals.len() > 400 {
                self.studio.signals.pop_front();
            }
        }
    }

    async fn studio_evaluate(&mut self, l: &Launch, symbol: &str, f: &TickFeatures, now: TimestampMs) {
        let mut ctx = self.tick.symbols.get(symbol).map(|s| s.context.clone()).unwrap_or_default();
        // The context is refreshed once per second; the M1 candle in progress is taken now.
        ctx.forming_m1 = self.market.forming(symbol, Timeframe::M1).map(|c| crate::tickflow::ctx_bars(&[c])[0]);
        let (regime, regime_detail) = aegis_tick::indic::classify(ctx.bars.as_slice(), &aegis_tick::indic::RegimeParams::default());
        let mid = (f.bid + f.ask) / 2.0;
        let mut sig = StudioSignal {
            ts_ms: now,
            launch_id: l.launch_id.clone(),
            kind: l.kind,
            symbol: symbol.to_string(),
            strategy_id: l.strategy_id.clone(),
            version: l.version,
            state: SignalState::Wait,
            side: None,
            price: mid,
            spread_points: f.spread_points,
            regime: format!("{} ({regime_detail})", regime.label()),
            data_quality: if f.degraded { "dégradée (tick suspect ou trou)".into() } else { format!("ok — activité {}", f.activity) },
            score: None,
            evidence: Vec::new(),
            reasons: Vec::new(),
            rejections: Vec::new(),
            invalidation: String::new(),
            tp_points: 0.0,
            sl_points: 0.0,
            decision_id: None,
            order_cid: None,
        };
        // ---- data first: an absence of valid data is never a signal.
        let quality = self.market.quality(symbol, now);
        let blocking: Vec<String> = quality.iter().filter(|i| i.blocks_trading()).map(|i| i.describe()).collect();
        if f.degraded || !blocking.is_empty() {
            sig.state = SignalState::DataInvalid;
            sig.rejections = if blocking.is_empty() { vec!["tick suspect ou après un trou: aucune décision".into()] } else { blocking };
            self.studio_record(sig);
            return;
        }
        let key = (l.launch_id.clone(), symbol.to_string());
        let Some(r) = self.studio.runners.get_mut(&key) else { return };
        let signal = r.strategy.evaluate(f, &ctx);
        let wait_why = if signal.is_none() { r.strategy.wait_reason(symbol) } else { None };
        // V6: say which strategy is active, and log every switch (never silent).
        let mut switch = None;
        if let Some(sel) = r.strategy.diagnostics().and_then(|d| d.get("selections").cloned()).and_then(|v| v.as_array().cloned()).and_then(|a| a.into_iter().find(|x| x["symbol"] == symbol)) {
            let chosen = sel["chosen"].as_str().map(String::from);
            sig.reasons.push(format!("V6: régime {} → {} ({})", sel["regime_label"].as_str().unwrap_or("-"), chosen.as_deref().unwrap_or("aucune"), sel["why_chosen"].as_str().unwrap_or("")));
            if let Some(rej) = sel["rejected"].as_array() {
                for x in rej {
                    sig.rejections.push(format!("V6 écarte {}: {}", x[0].as_str().unwrap_or("?"), x[1].as_str().unwrap_or("")));
                }
            }
            if r.last_choice != chosen {
                switch = Some((r.last_choice.clone(), chosen.clone()));
                r.last_choice = chosen;
            }
        }
        if let Some((from, to)) = switch {
            self.log("info", "studio", format!("{} {symbol}: V6 passe de {} à {} (lancement {})", l.strategy_name, from.as_deref().unwrap_or("aucune"), to.as_deref().unwrap_or("aucune"), l.launch_id));
            self.audit("engine", "v6_switch", json!({ "launch_id": l.launch_id, "symbol": symbol, "from": from, "to": to })).await;
        }
        let Some(s) = signal else {
            sig.state = SignalState::Wait;
            sig.reasons.push(wait_why.unwrap_or_else(|| "conditions de la stratégie non réunies".into()));
            if let Some(diag) = self.studio_wait_detail(&l.strategy_id, f, &ctx) {
                sig.rejections.extend(diag);
            }
            self.studio_record(sig);
            return;
        };
        sig.side = Some(s.side);
        sig.score = Some(s.strength);
        sig.evidence = s.evidence.clone();
        sig.reasons.push(s.reason.clone());
        sig.invalidation = s.invalidation.clone();
        sig.price = if s.side == Side::Buy { f.ask } else { f.bid };
        // ---- one strategy through the fusion checks (costs, spread variation, news).
        let fcfg = launch_fusion(&self.cfg.tick.fusion);
        let sub = s.evidence.iter().find(|(k, _)| k == "v6_choice").map(|(_, v)| [named::V1, named::V2, named::V3, named::V4, named::V5].get((*v as usize).saturating_sub(1)).map(|x| x.to_string())).and_then(|x| x);
        let d = fusion::fuse(symbol, f, &ctx, vec![s.clone()], &|_| 1.0, &fcfg);
        sig.tp_points = d.tp_points;
        sig.sl_points = d.sl_points;
        if d.action == DecisionAction::Wait {
            sig.state = SignalState::NoTrade;
            sig.rejections.extend(d.contradictions.clone());
            if sig.rejections.is_empty() {
                sig.rejections.extend(d.reasons.iter().cloned());
            }
            self.studio_record(sig);
            return;
        }
        let side = s.side;
        let state = if side == Side::Buy { SignalState::Buy } else { SignalState::Sell };
        if !self.symbol_enabled(symbol) {
            sig.state = SignalState::NoTrade;
            sig.rejections.push(format!("{symbol} désactivé par l'utilisateur"));
            self.studio_record(sig);
            return;
        }
        if l.paused {
            sig.state = SignalState::NoTrade;
            sig.rejections.push("lancement suspendu: aucune nouvelle entrée".into());
            self.studio_record(sig);
            return;
        }
        // ---- FORWARD: simulated position, never an order.
        if l.kind == LaunchKind::Forward {
            let point = self.specs.get(symbol).map(|s| s.point).filter(|p| *p > 0.0).or_else(|| named_point(f)).unwrap_or(1e-5);
            let r = self.studio.runners.get_mut(&key).expect("present");
            if r.paper.is_some() {
                sig.state = state;
                sig.reasons.push("SIMULATION: position simulée déjà ouverte".into());
            } else {
                let entry = if side == Side::Buy { f.ask } else { f.bid };
                let sgn = side.sign();
                r.paper = Some(PaperPos { side, entry, tp: entry + sgn * d.tp_points * point, sl: entry - sgn * d.sl_points * point, opened_ms: now, cost_points: d.cost_points - f.spread_points, point });
                sig.state = state;
                sig.reasons.push(format!("SIMULATION: position simulée ouverte à {entry} (cible {:.1} pts, stop {:.1} pts) — aucun ordre envoyé", d.tp_points, d.sl_points));
            }
            self.studio_record(sig);
            return;
        }
        // ---- DEMO / REAL: the common entry pipeline (checks, risk, persistence, order).
        let account_ok = match (l.kind, self.account.as_ref()) {
            (LaunchKind::Demo, Some(a)) => a.trade_mode != AccountTradeMode::Real || self.terminal() == Some(TerminalKind::Simulator),
            (LaunchKind::Real, Some(a)) => a.trade_mode == AccountTradeMode::Real,
            _ => false,
        };
        let same_account = self.account.as_ref().map(|a| a.login) == l.account_login;
        if !account_ok || !same_account {
            sig.state = SignalState::NoTrade;
            sig.rejections.push(format!("compte connecté différent de celui du lancement ({})", l.account_login.map(|x| x.to_string()).unwrap_or_else(|| "-".into())));
            self.studio_record(sig);
            return;
        }
        let cfg = self.cfg.tick.clone();
        let r = self.studio.runners.get(&key).expect("present");
        if now - r.last_entry_ms < cfg.entry_min_interval_ms {
            sig.state = SignalState::NoTrade;
            sig.rejections.push(format!("espacement minimal entre deux entrées ({} ms)", cfg.entry_min_interval_ms));
            self.studio_record(sig);
            return;
        }
        let open_here = self.tick.ticket_meta.values().filter(|m| m.symbol == symbol && m.launch_id.as_deref() == Some(l.launch_id.as_str())).count()
            + self.tick.pending_meta.values().filter(|m| m.symbol == symbol && m.launch_id.as_deref() == Some(l.launch_id.as_str())).count();
        if open_here >= cfg.max_positions_per_symbol {
            sig.state = SignalState::NoTrade;
            sig.rejections.push(format!("{open_here} position(s) de ce lancement déjà ouverte(s) sur {symbol} (maximum {})", cfg.max_positions_per_symbol));
            self.studio_record(sig);
            return;
        }
        if self.inflight.values().any(|x| x == symbol) {
            sig.state = SignalState::NoTrade;
            sig.rejections.push("un ordre est déjà en cours sur cet instrument".into());
            self.studio_record(sig);
            return;
        }
        let Some(spec) = self.specs.get(symbol).cloned() else {
            sig.state = SignalState::DataInvalid;
            sig.rejections.push("spécification de l'instrument inconnue".into());
            self.studio_record(sig);
            return;
        };
        if let Some(r) = self.studio.runners.get_mut(&key) {
            r.last_entry_ms = now;
        }
        let mut d = d;
        let min_pts = spec.stops_level_points + f.spread_points + 2.0;
        if spec.stops_level_points > 0.0 && (d.tp_points < min_pts || d.sl_points < min_pts) {
            d.tp_points = d.tp_points.max(min_pts);
            d.sl_points = d.sl_points.max(min_pts);
            sig.reasons.push(format!("distances portées au minimum du broker + marge ({min_pts:.1} pts)"));
        }
        let no_stop = l.no_individual_stop;
        let intent = SignalIntent {
            side,
            sl_distance: d.sl_points * spec.point,
            tp_distance: d.tp_points * spec.point,
            reason: format!("[lancement {}] {}", l.launch_id, s.reason),
            evidence: s.evidence.clone(),
        };
        let features = f.vector();
        let alignment = ctx.mtf_bias.map(|(b, st)| if b == side { st } else { -st }).unwrap_or(0.0);
        let news_state = if ctx.news_blocked { "suspended" } else if ctx.news_caution { "caution" } else { "allowed" }.to_string();
        let src = EntrySource {
            strategy_id: l.strategy_id.clone(),
            stage: StrategyStage::Research,
            regimes_ok: true,
            regime: Regime::Unknown,
            tick: Some(TickEntry {
                decision: d,
                learned_probability: Err("lancement manuel: probabilité du modèle Fast Learning non appliquée".into()),
                features,
                context_alignment: alignment,
                news_state,
                virtual_sl: no_stop || cfg.sl_mode == crate::tickflow::SlMode::Virtual,
                emergency_sl_multiple: if no_stop { self.cfg.studio.no_stop_emergency_multiple } else { cfg.emergency_sl_multiple },
                no_individual_stop: no_stop,
                launch_id: Some(l.launch_id.clone()),
                sub_strategy: sub,
            }),
            launch: Some(LaunchRef { launch_id: l.launch_id.clone(), probability_gate: l.probability_gate, account_kind: l.kind }),
        };
        let out = self.handle_entry_from(src, symbol, Timeframe::M1, now, intent).await;
        sig.decision_id = Some(out.decision_id.clone());
        match out.outcome.as_str() {
            "approved" if out.cid.is_some() => {
                sig.state = state;
                sig.order_cid = out.cid.clone();
                sig.reasons.push(format!("ordre envoyé ({}) — exécution confirmée seulement par le terminal", out.cid.clone().unwrap_or_default()));
            }
            "observed" => {
                sig.state = state;
                sig.reasons.push("observé: mode MONITOR, aucun ordre".into());
            }
            _ => {
                sig.state = SignalState::RiskBlocked;
                sig.rejections.extend(out.failures.clone());
            }
        }
        self.studio_record(sig);
    }

    /// Why a strategy is waiting, when it can say (rules: each condition; V2: first filter).
    fn studio_wait_detail(&self, id: &str, f: &TickFeatures, ctx: &MarketContext) -> Option<Vec<String>> {
        let key = self.studio.runners.keys().find(|(_, s)| s == &f.symbol).cloned();
        let r = key.and_then(|k| self.studio.runners.get(&k))?;
        let d = r.strategy.diagnostics()?;
        if let Some(last) = d.get("last").and_then(Value::as_array) {
            let row = last.iter().find(|x| x["symbol"] == f.symbol)?;
            let mut out = Vec::new();
            for side in ["buy", "sell"] {
                for c in row[side]["conditions"].as_array().into_iter().flatten() {
                    if c[2] != true {
                        out.push(format!("{}: {} non satisfaite (valeur {})", if side == "buy" { "achat" } else { "vente" }, c[0].as_str().unwrap_or("?"), c[1].as_f64().map(|v| format!("{v:.3}")).unwrap_or_else(|| "indisponible".into())));
                    }
                }
            }
            return Some(out);
        }
        if id == named::V2 || r.strategy.params().get("confirm_observations").is_some() {
            let v2 = named::V2TickMomentum::with_params(serde_json::from_value(r.strategy.params()).ok()?);
            return Some(vec![match v2.conditions(f) {
                Ok(_) => "conditions réunies, confirmation en cours sur les observations suivantes".to_string(),
                Err(e) => e,
            }]);
        }
        let _ = ctx;
        None
    }

    async fn studio_paper_exits(&mut self, symbol: &str, f: &TickFeatures, now: TimestampMs) {
        let max_hold = self.cfg.tick.exit.max_hold_ms * 2;
        let mut closed = Vec::new();
        for ((lid, sym), r) in self.studio.runners.iter_mut().filter(|((_, s), _)| s == symbol) {
            let Some(p) = r.paper.clone() else { continue };
            let px = if p.side == Side::Buy { f.bid } else { f.ask };
            let sgn = p.side.sign();
            let (hit, reason) = if (px - p.tp) * sgn >= 0.0 {
                (true, "cible atteinte")
            } else if (px - p.sl) * sgn <= 0.0 {
                (true, "stop atteint")
            } else if now - p.opened_ms >= max_hold {
                (true, "durée maximale")
            } else {
                (false, "")
            };
            if hit {
                let net = (px - p.entry) * sgn / p.point - p.cost_points.max(0.0);
                closed.push(PaperTrade { launch_id: lid.clone(), symbol: sym.clone(), side: p.side, entry: p.entry, exit: px, entry_ms: p.opened_ms, exit_ms: now, net_points: net, reason: reason.into() });
                r.paper = None;
            }
        }
        if closed.is_empty() {
            return;
        }
        for t in closed {
            let fr = self.studio.forward.entry(t.launch_id.clone()).or_default();
            fr.trades += 1;
            if t.net_points > 0.0 {
                fr.wins += 1;
            }
            fr.net_points += t.net_points;
            fr.last.push(t.clone());
            if fr.last.len() > 50 {
                fr.last.remove(0);
            }
            self.log("info", "studio", format!("SIMULATION {} {}: {} {:+.1} pts ({})", t.launch_id, t.symbol, t.side, t.net_points, t.reason));
        }
        let _ = self.store.kv_set("studio_forward", &self.studio.forward).await;
    }

    /// A tick position closed at the broker: remember the result for V6's recent results.
    pub(crate) fn studio_note_closed(&mut self, strategy_id: &str, sub: Option<&str>, net: f64) {
        for id in std::iter::once(strategy_id).chain(sub) {
            let q = self.studio.recent.entry(id.to_string()).or_default();
            q.push_back(net);
            while q.len() > 30 {
                q.pop_front();
            }
        }
    }

    // -------------------------------------------------------------- Quick Lab

    pub(crate) fn start_quicklab(&mut self, req: QuickLabRequest, reply: tokio::sync::oneshot::Sender<crate::command::Reply>) {
        let now = now_ms();
        let mut steps: Vec<Value> = Vec::new();
        // 1. technical validation
        let built = match (&req.id, &req.params) {
            (Some(id), None) => match self.studio.defs.get(id) {
                Some(d) => build_def(d).map(|s| (s, d.id.clone(), d.name.clone(), d.base.clone(), d.params.clone())),
                None => Err(format!("stratégie {id} introuvable")),
            },
            (id, Some(p)) => {
                let id = id.clone().filter(|x| !x.is_empty()).unwrap_or_else(|| if req.base.is_some() { "custom_essai_variante".into() } else { "custom_essai".into() });
                let name = p.get("name").and_then(Value::as_str).unwrap_or("Essai Quick Lab").to_string();
                let base = req.base.clone().or_else(|| self.studio.defs.get(&id).and_then(|d| d.base.clone())).or_else(|| (!rules::is_custom_id(&id)).then(|| id.clone()));
                let build_id = if base.as_deref() == Some(id.as_str()) { None } else { base.clone() };
                build(&id, &name, build_id.as_deref(), p).map(|s| (s, id.clone(), name, base, p.clone()))
            }
            (None, None) => Err("choisissez une stratégie enregistrée ou fournissez des paramètres".into()),
        };
        let (strategy, id, name, base, params) = match built {
            Ok(x) => {
                steps.push(json!({ "step": "validation_technique", "status": "ok", "detail": format!("stratégie {} construite: paramètres valides", x.1) }));
                x
            }
            Err(e) => {
                steps.push(json!({ "step": "validation_technique", "status": "error", "detail": e }));
                let report = json!({ "ts_ms": now, "steps": steps, "ok": false });
                self.studio.quicklab = Some(report.clone());
                let _ = reply.send(Err(format!("Quick Lab: validation technique refusée: {}", report["steps"][0]["detail"].as_str().unwrap_or(""))));
                return;
            }
        };
        // 2. logic check
        let mut lint: Vec<String> = Vec::new();
        if rules::is_custom_id(&id) && base.is_none() {
            if let Ok(spec) = serde_json::from_value::<rules::RuleSpec>(params.clone()) {
                lint = spec.lint();
                steps.push(json!({ "step": "regles", "status": "ok", "detail": spec.describe() }));
            }
        }
        if strategy.no_individual_stop() && !lint.iter().any(|l| l.contains("RISQUE")) {
            lint.push("ATTENTION RISQUE ÉLEVÉ: aucun stop-loss individuel (stop d'urgence du Risk Guardian conservé)".into());
        }
        steps.push(json!({ "step": "verification_logique", "status": if lint.iter().any(|l| l.starts_with("ERREUR")) { "error" } else if lint.is_empty() { "ok" } else { "warning" }, "detail": if lint.is_empty() { vec!["aucune incohérence détectée".to_string()] } else { lint.clone() } }));
        // 4. current ticks (done now, before the background backtest)
        let mut current = Vec::new();
        for (sym, st) in self.tick.symbols.iter() {
            let Some(f) = st.features.as_ref() else { continue };
            let fresh = match build(&id, &name, if base.as_deref() == Some(id.as_str()) { None } else { base.as_deref() }, &params) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let mut cx = st.context.clone();
            cx.forming_m1 = self.market.forming(sym, Timeframe::M1).map(|c| crate::tickflow::ctx_bars(&[c])[0]);
            let sig = fresh.evaluate(f, &cx);
            let mut detail = Vec::new();
            if let Some(d) = fresh.diagnostics() {
                if let Some(last) = d.get("last").and_then(Value::as_array).and_then(|a| a.first()) {
                    for side in ["buy", "sell"] {
                        for c in last[side]["conditions"].as_array().into_iter().flatten() {
                            detail.push(format!("{} {}: {} (valeur {})", if side == "buy" { "achat" } else { "vente" }, if c[2] == true { "✓" } else { "✗" }, c[0].as_str().unwrap_or(""), c[1].as_f64().map(|v| format!("{v:.3}")).unwrap_or_else(|| "indisponible".into())));
                        }
                    }
                }
                if let Some(sel) = d.get("selections").and_then(Value::as_array).and_then(|a| a.first()) {
                    detail.push(format!("V6: régime {} → {} ({})", sel["regime_label"].as_str().unwrap_or("-"), sel["chosen"].as_str().unwrap_or("aucune"), sel["why_chosen"].as_str().unwrap_or("")));
                }
            }
            current.push(json!({
                "symbol": sym,
                "ts_ms": f.ts_ms,
                "degraded": f.degraded,
                "signal": sig.as_ref().map(|s| json!({ "side": s.side, "reason": s.reason, "score": s.strength, "tp_points": s.tp_points, "sl_points": s.sl_points })),
                "detail": detail,
                "note": "une seule observation (instance neuve): une condition de persistance ne peut pas encore être confirmée",
            }));
        }
        steps.push(json!({ "step": "analyse_ticks_actuels", "status": if current.is_empty() { "skipped" } else { "ok" }, "detail": if current.is_empty() { json!("aucun tick reçu pour l'instant") } else { json!(current) } }));
        // 3. quick backtest on archived ticks (background)
        let Some(lab) = &self.tick.lab else {
            steps.push(json!({ "step": "test_historique", "status": "skipped", "detail": "archive des ticks indisponible" }));
            let report = self.quicklab_report(now, &id, &name, steps, Value::Null);
            let _ = reply.send(Ok(report.to_string()));
            return;
        };
        let root = lab.root.clone();
        let tbr = crate::tickflow::TickBacktestRequest {
            symbol: req.symbol.clone(),
            from_ms: if req.hours > 0 { now - req.hours * 3_600_000 } else { 0 },
            to_ms: 0,
            strategies: vec![id.clone()],
            volume: 0.01,
            latency_ms: 150,
            folds: 3,
            learn: false,
            data_origin: req.data_origin.clone(),
        };
        let spec = self.specs.get(&req.symbol).cloned();
        let rc = self.risk.config().clone();
        let fcfg = self.cfg.tick.features.clone();
        let fusion_cfg = launch_fusion(&self.cfg.tick.fusion);
        let exit_cfg = self.cfg.tick.exit.clone();
        let candles: HashMap<Timeframe, Vec<Candle>> = [Timeframe::M1, Timeframe::M5, Timeframe::M15, Timeframe::H1].into_iter().map(|tf| (tf, self.market.candles(&req.symbol, tf))).collect();
        let news: Vec<(TimestampMs, String)> = self.news_events.iter().filter(|e| e.impact == aegis_news::Impact::High).map(|e| (e.ts_ms, e.currency.clone())).collect();
        let tx = self.internal_tx.clone();
        self.studio.quicklab_running = true;
        let head = json!({ "id": id, "name": name, "steps": steps, "ts_ms": now });
        tokio::task::spawn_blocking(move || {
            let outcome = crate::tickflow::run_tick_backtest_built(&root, &tbr, spec, &rc, &fcfg, &fusion_cfg, &exit_cfg, vec![(strategy, 1.0)], &candles, &news);
            let _ = tx.blocking_send(crate::command::Internal::QuickLabDone { reply, head, req: tbr, outcome });
        });
    }

    fn quicklab_report(&mut self, now: TimestampMs, id: &str, name: &str, steps: Vec<Value>, backtest: Value) -> Value {
        let ok = !steps.iter().any(|s| s["status"] == "error");
        let report = json!({
            "ts_ms": now,
            "id": id,
            "name": name,
            "ok": ok,
            "steps": steps,
            "backtest": backtest,
            "next": ["forward test (lancement FORWARD: signaux + positions simulées)", "essai d'exécution sur compte DÉMO", "lancement manuel (démo ou réel)"],
            "limits": "Test rapide sur l'historique archivé disponible: résultat de recherche, pas une performance future. Le lancement n'exige pas de bon résultat ici.",
        });
        self.studio.quicklab = Some(report.clone());
        self.studio.quicklab_running = false;
        report
    }

    pub(crate) async fn on_quicklab_done(&mut self, head: Value, req: crate::tickflow::TickBacktestRequest, outcome: crate::tickflow::TickBacktestOutcome) -> crate::command::Reply {
        let now = now_ms();
        let mut steps: Vec<Value> = head["steps"].as_array().cloned().unwrap_or_default();
        let id = head["id"].as_str().unwrap_or("").to_string();
        let name = head["name"].as_str().unwrap_or("").to_string();
        let backtest = match outcome {
            Ok((summary, _, per)) => {
                let origin = if req.data_origin == "synthetic" { DataOrigin::Synthetic } else { DataOrigin::Broker };
                // Saved strategies: the out-of-sample result becomes evidence for a launch
                // that asks for the probability gate (never a condition to launch).
                if self.studio.defs.contains_key(&id) {
                    for (sid, trades, wins, net) in &per {
                        let ev = crate::view::EvidenceView {
                            strategy_id: sid.clone(),
                            symbol: req.symbol.clone(),
                            timeframe: "TICK".into(),
                            run_id: new_id("qlab"),
                            origin,
                            trades: *trades,
                            wins: *wins,
                            net: *net,
                            win_probability: if *trades >= 30 { aegis_strategy::wilson_lower_bound(*wins, *trades, 1.0) } else { None },
                        };
                        self.evidence.insert(crate::engine::evidence_key(sid, &req.symbol, "TICK"), ev.clone());
                        let _ = self.store.kv_set(&format!("tick_evidence:{sid}:{}", req.symbol), &ev).await;
                    }
                }
                steps.push(json!({ "step": "test_historique", "status": "ok", "detail": format!("{} ticks {} rejoués ({}), {} transactions", summary["ticks"], req.symbol, if req.data_origin == "synthetic" { "SIMULATEUR" } else { "broker" }, summary["metrics"]["trades"]) }));
                summary
            }
            Err(e) => {
                steps.push(json!({ "step": "test_historique", "status": "warning", "detail": e }));
                Value::Null
            }
        };
        let report = self.quicklab_report(now, &id, &name, steps, backtest);
        self.audit("user", "quicklab", json!({ "id": id, "symbol": req.symbol, "ok": report["ok"], "trades": report["backtest"]["metrics"]["trades"] })).await;
        Ok(format!("Quick Lab {id}: {}", if report["ok"] == true { "terminé" } else { "erreurs à corriger" }))
    }

    // -------------------------------------------------------------- view

    pub(crate) fn studio_view(&self) -> StudioView {
        let mut runners: Vec<Value> = self
            .studio
            .runners
            .iter()
            .map(|((lid, sym), r)| json!({ "launch_id": lid, "symbol": sym, "strategy": r.strategy.id(), "last": r.last, "v6_choice": r.last_choice, "paper": r.paper, "diagnostics": r.strategy.diagnostics() }))
            .collect();
        runners.sort_by(|a, b| a["launch_id"].as_str().cmp(&b["launch_id"].as_str()).then(a["symbol"].as_str().cmp(&b["symbol"].as_str())));
        StudioView {
            definitions: self.studio.defs.values().cloned().collect(),
            launches: self.studio.launches.iter().rev().cloned().collect(),
            signals: self.studio.signals.iter().rev().take(200).cloned().collect(),
            runners,
            forward: self.studio.forward.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            catalog: rules::catalog(),
            quicklab: self.studio.quicklab.clone(),
            quicklab_running: self.studio.quicklab_running,
            counts: self.studio.counts.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            recent: self.studio.recent.iter().map(|(k, v)| (k.clone(), (v.len() as u32, v.iter().sum::<f64>()))).collect(),
        }
    }
}

fn named_point(f: &TickFeatures) -> Option<f64> {
    let p = (f.ask - f.bid) / f.spread_points;
    (f.spread_points > 0.0 && p.is_finite() && p > 0.0).then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_and_launch_fusion() {
        assert_eq!(slug("Vitesse & Spread — test 2"), "vitesse_spread_test_2");
        assert_eq!(slug("   "), "strategie");
        let f = launch_fusion(&FusionConfig::default());
        assert_eq!(f.min_score, 0.0);
        assert!(f.mtf_veto_strength > 1.0, "no candle veto for one launched strategy");
        assert_eq!(f.min_target_cost_ratio, FusionConfig::default().min_target_cost_ratio, "costs still checked");
    }

    #[test]
    fn variants_keep_their_own_identity() {
        let v = build("custom_v2_lent", "V2 lent", Some(named::V2), &json!({ "min_velocity": 5.0 })).unwrap();
        assert_eq!(v.id(), "custom_v2_lent");
        assert_eq!(v.params()["min_velocity"], 5.0);
        assert!(build("custom_x", "x", Some(named::V2), &json!({ "min_velocity": -1.0 })).is_err());
        // Named strategies build directly.
        assert_eq!(build(named::V6, "V6", None, &json!({})).unwrap().id(), named::V6);
    }
}
