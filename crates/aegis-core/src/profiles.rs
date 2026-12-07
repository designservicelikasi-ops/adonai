//! OBJECTIVES, LIMITS AND PROFILES.
//!
//! * **Objectives**: daily / weekly / monthly profit targets, each as an amount or a
//!   percentage of the balance or equity at the start of the period; reset hour and time
//!   zone of the accounting day; costs included or not; what happens when a target is
//!   reached (notify only, stop new entries — the default —, or propose closing AEGIS's
//!   positions, which the user must confirm); maximum daily loss as an amount; pause of new
//!   entries after N execution errors in a row, resumed by the user only. An objective is a
//!   target, never a promise: it never increases a size and never creates a trade. Its only
//!   power is to stop new entries (or propose a closure the user confirms).
//! * **Profiles**: named snapshots of the risk configuration + objectives, kept apart for
//!   DEMO and REAL accounts (a REAL profile is applied only while a REAL account is
//!   connected, a DEMO profile never on a REAL account). Save, duplicate, rename, compare,
//!   export / import, apply. Applying anything first takes a backup of the current settings,
//!   which can be restored.
//! * **Change history**: who changed what, when, with the before / after values.
//! * **Interface preferences** (theme…): stored by the engine so every window agrees.

use crate::engine::Engine;
use aegis_risk::{DayStats, RiskConfig};
use aegis_types::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_HISTORY: usize = 300;
const MAX_BACKUPS: usize = 40;
const MAX_PROFILES: usize = 60;

// ------------------------------------------------------------------ objectives

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TargetUnit {
    /// Amount in account currency.
    #[default]
    Amount,
    /// Percentage of the balance / equity at the start of the period.
    Percent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub value: f64,
    #[serde(default)]
    pub unit: TargetUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveBase {
    #[default]
    Balance,
    Equity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ObjectivePolicy {
    /// Only an alert: entries continue.
    Notify,
    /// No new entry until the period ends (default).
    #[default]
    StopEntries,
    /// No new entry, and AEGIS proposes closing its own positions: the user confirms.
    CloseConfirmed,
}

impl ObjectivePolicy {
    pub fn label(self) -> &'static str {
        match self {
            ObjectivePolicy::Notify => "notification seulement",
            ObjectivePolicy::StopEntries => "arrêt des nouvelles entrées",
            ObjectivePolicy::CloseConfirmed => "arrêt des entrées + fermeture proposée (à confirmer)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Objectives {
    /// Off: nothing is checked here (the Risk Config's own goal and limits still apply).
    pub enabled: bool,
    pub daily: Option<Target>,
    pub weekly: Option<Target>,
    pub monthly: Option<Target>,
    /// Reference of a percentage target.
    pub base: ObjectiveBase,
    /// Local hour (0–23) at which the accounting day starts.
    pub reset_hour: u8,
    /// Time zone of that hour, minutes from UTC (e.g. 60 = UTC+1, Lubumbashi = 120).
    pub tz_offset_minutes: i32,
    /// true: targets are measured after commission, swap and fees (net); false: gross.
    pub include_costs: bool,
    pub policy: ObjectivePolicy,
    /// Maximum loss of the day in account currency (realized + floating); None = off.
    pub max_daily_loss_amount: Option<f64>,
    /// New entries pause after this many execution errors in a row (0 = off).
    pub pause_after_exec_errors: u32,
    /// Length of that pause in minutes; 0 = until the user resumes (default).
    pub exec_error_pause_minutes: u32,
}

impl Default for Objectives {
    fn default() -> Self {
        Objectives {
            enabled: false,
            daily: None,
            weekly: None,
            monthly: None,
            base: ObjectiveBase::Balance,
            reset_hour: 0,
            tz_offset_minutes: 0,
            include_costs: true,
            policy: ObjectivePolicy::StopEntries,
            max_daily_loss_amount: None,
            pause_after_exec_errors: 3,
            exec_error_pause_minutes: 0,
        }
    }
}

impl Objectives {
    pub fn validate(&self) -> Result<(), String> {
        for (name, t) in [("journalier", &self.daily), ("hebdomadaire", &self.weekly), ("mensuel", &self.monthly)] {
            if let Some(t) = t {
                let max = if t.unit == TargetUnit::Percent { 1_000.0 } else { 1e9 };
                if !(t.value.is_finite() && t.value > 0.0 && t.value <= max) {
                    return Err(format!("objectif {name}: valeur positive attendue{}", if t.unit == TargetUnit::Percent { " (au plus 1000 %)" } else { "" }));
                }
            }
        }
        if self.reset_hour > 23 {
            return Err("heure de remise à zéro: 0 à 23".into());
        }
        if !(-720..=840).contains(&self.tz_offset_minutes) {
            return Err("fuseau horaire: de UTC−12 à UTC+14".into());
        }
        if let Some(l) = self.max_daily_loss_amount {
            if !(l.is_finite() && l > 0.0) {
                return Err("perte journalière maximale: montant positif attendu".into());
            }
        }
        if self.exec_error_pause_minutes > 24 * 60 {
            return Err("pause après erreur d'exécution: 0 (reprise manuelle) à 1440 minutes".into());
        }
        if self.pause_after_exec_errors > 100 {
            return Err("pause après erreurs d'exécution: 0 (désactivée) à 100".into());
        }
        Ok(())
    }

    /// Shift of the accounting day for [`DayStats`].
    pub fn day_offset_ms(&self) -> i64 {
        aegis_risk::day_offset(self.reset_hour, self.tz_offset_minutes)
    }
}

/// Balance / equity at the start of the current week and month (for % targets).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PeriodBases {
    pub week: i64,
    pub week_balance: f64,
    pub week_equity: f64,
    pub month: i64,
    pub month_balance: f64,
    pub month_equity: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Day,
    Week,
    Month,
}

impl Period {
    pub fn label(self) -> &'static str {
        match self {
            Period::Day => "journalier",
            Period::Week => "hebdomadaire",
            Period::Month => "mensuel",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetStatus {
    pub period: Period,
    /// Target in account currency (a percentage converted with its base).
    pub amount: f64,
    pub unit: TargetUnit,
    pub value: f64,
    /// Base used for a percentage (balance / equity at the start of the period).
    pub base_value: Option<f64>,
    pub achieved: f64,
    pub remaining: f64,
    pub progress_pct: f64,
    pub reached: bool,
    pub detail: String,
}

/// Where each target stands. Pure: `day` holds the day / week / month totals.
pub fn target_statuses(o: &Objectives, day: &DayStats, bases: &PeriodBases) -> Vec<TargetStatus> {
    let mut out = Vec::new();
    let net = o.include_costs;
    let basis = if net { "net (coûts inclus)" } else { "brut (hors coûts)" };
    let pick = |b: f64, e: f64| if o.base == ObjectiveBase::Equity { e } else { b };
    let day_base = pick(day.start_balance, day.start_equity);
    let rows = [
        (Period::Day, &o.daily, if net { day.realized_net() } else { day.realized_gross }, day_base),
        (Period::Week, &o.weekly, if net { day.week_net } else { day.week_gross }, if bases.week == day.week && bases.week_balance > 0.0 { pick(bases.week_balance, bases.week_equity) } else { day_base }),
        (Period::Month, &o.monthly, if net { day.month_net } else { day.month_gross }, if bases.month == day.month && bases.month_balance > 0.0 { pick(bases.month_balance, bases.month_equity) } else { day_base }),
    ];
    for (period, target, achieved, base) in rows {
        let Some(t) = target else { continue };
        let (amount, base_value) = match t.unit {
            TargetUnit::Amount => (t.value, None),
            TargetUnit::Percent => (base * t.value / 100.0, Some(base)),
        };
        if !(amount.is_finite() && amount > 0.0) {
            out.push(TargetStatus { period, amount: 0.0, unit: t.unit, value: t.value, base_value, achieved, remaining: 0.0, progress_pct: 0.0, reached: false, detail: format!("objectif {}: base inconnue (aucun solde reçu)", period.label()) });
            continue;
        }
        let reached = achieved >= amount - 1e-9;
        let progress = achieved / amount * 100.0;
        out.push(TargetStatus {
            period,
            amount,
            unit: t.unit,
            value: t.value,
            base_value,
            achieved,
            remaining: (amount - achieved).max(0.0),
            progress_pct: progress,
            reached,
            detail: format!(
                "objectif {} {basis}: {achieved:.2} / {amount:.2}{} ({progress:.0} %){}",
                period.label(),
                if t.unit == TargetUnit::Percent { format!(" ({} % de {base:.2})", t.value) } else { String::new() },
                if reached { " — ATTEINT" } else { "" }
            ),
        });
    }
    out
}

/// Loss of the day (positive number), realized + floating when the equity is known.
pub fn day_loss(day: &DayStats, equity_now: Option<f64>) -> f64 {
    let pnl = match equity_now {
        Some(e) => day.net_pnl(e),
        None => day.realized_net(),
    };
    (-pnl).max(0.0)
}

// ------------------------------------------------------------------ profiles

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileKind {
    Prudent,
    Equilibre,
    Personnalise,
    Experimental,
}

impl ProfileKind {
    pub fn label(self) -> &'static str {
        match self {
            ProfileKind::Prudent => "prudent",
            ProfileKind::Equilibre => "équilibré",
            ProfileKind::Personnalise => "personnalisé",
            ProfileKind::Experimental => "expérimental",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountScope {
    Demo,
    Real,
}

impl AccountScope {
    pub fn label(self) -> &'static str {
        match self {
            AccountScope::Demo => "DÉMO",
            AccountScope::Real => "RÉEL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub kind: ProfileKind,
    pub account: AccountScope,
    pub note: String,
    pub created_ms: TimestampMs,
    pub updated_ms: TimestampMs,
    /// Built by AEGIS (can be duplicated, not overwritten or deleted).
    #[serde(default)]
    pub builtin: bool,
    pub risk: RiskConfig,
    pub objectives: Objectives,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Backup {
    pub backup_id: String,
    pub ts_ms: TimestampMs,
    pub actor: String,
    pub reason: String,
    pub risk: RiskConfig,
    pub objectives: Objectives,
}

/// One configuration change: who, what, when, values before / after.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeEntry {
    pub ts_ms: TimestampMs,
    pub actor: String,
    pub what: String,
    /// Changed fields: (field, before, after).
    pub fields: Vec<(String, Value, Value)>,
    pub backup_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloseProposal {
    pub ts_ms: TimestampMs,
    pub reason: String,
    pub tickets: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub(crate) struct Persisted {
    pub objectives: Objectives,
    pub bases: PeriodBases,
    pub profiles: BTreeMap<String, Profile>,
    pub backups: VecDeque<Backup>,
    pub history: VecDeque<ChangeEntry>,
    pub ui_prefs: Value,
    /// Execution errors in a row, and the pause they caused (manual resume only).
    pub exec_errors: u32,
    pub exec_pause: Option<(TimestampMs, String)>,
    /// Alerts already sent ("day:<n>", "week:<n>", "month:<n>", "loss:<n>").
    pub notified: BTreeSet<String>,
    pub close_proposal: Option<CloseProposal>,
}

#[derive(Default)]
pub(crate) struct ProfileStore {
    pub p: Persisted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ProfilesView {
    pub profiles: Vec<Profile>,
    pub history: Vec<ChangeEntry>,
    pub backups: Vec<Value>,
    pub ui_prefs: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ObjectivesView {
    pub objectives: Objectives,
    pub targets: Vec<TargetStatus>,
    pub currency: String,
    /// (loss of the day, limit) when a maximum daily loss amount is set.
    pub daily_loss: Option<(f64, f64)>,
    /// Realized (closed) result of the accounting day, net and gross.
    pub realized_net: f64,
    pub realized_gross: f64,
    /// Floating (unrealized) result of the open positions — NOT part of the targets.
    pub floating: f64,
    /// Costs of the day: commissions, swaps, fees (broker, negative = cost) and the
    /// estimated spread / measured slippage (positive = cost).
    pub costs: Value,
    pub blocks_entries: bool,
    pub block_reasons: Vec<String>,
    pub exec_errors: u32,
    pub exec_pause: Option<(TimestampMs, String)>,
    pub close_proposal: Option<CloseProposal>,
    pub next_reset_ms: Option<TimestampMs>,
    /// Mode banner: "COMPTE DÉMO" / "COMPTE RÉEL" / "SIMULATEUR" / "AUCUN COMPTE".
    pub account_banner: String,
    /// "ANALYSE" (no order), "SIMULATION" (forward tests running) or "EXÉCUTION".
    pub activity_banner: String,
    /// "EXÉCUTION ACTIVE" or "EXÉCUTION SUSPENDUE".
    pub execution_banner: String,
    pub execution_detail: String,
}

/// Field-level differences between two JSON objects (top level, and one level down).
pub fn diff_fields(before: &Value, after: &Value) -> Vec<(String, Value, Value)> {
    let mut out = Vec::new();
    let (Some(a), Some(b)) = (before.as_object(), after.as_object()) else {
        if before != after {
            out.push(("valeur".into(), before.clone(), after.clone()));
        }
        return out;
    };
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    for k in keys {
        let (x, y) = (a.get(k).cloned().unwrap_or(Value::Null), b.get(k).cloned().unwrap_or(Value::Null));
        if x == y {
            continue;
        }
        match (x.as_object(), y.as_object()) {
            (Some(_), Some(_)) => {
                for (sub, v1, v2) in diff_fields(&x, &y) {
                    out.push((format!("{k}.{sub}"), v1, v2));
                }
            }
            _ => out.push((k.clone(), x, y)),
        }
    }
    out
}

/// Profiles AEGIS provides (demo and real kept apart; "expérimental" is demo only).
pub fn builtin_profiles(now: TimestampMs) -> Vec<Profile> {
    let base = RiskConfig::default();
    let prudent = RiskConfig {
        risk_per_trade_pct: 0.25,
        max_daily_loss_pct: 1.0,
        max_open_positions: 2,
        max_trades_per_day: 100,
        max_consecutive_losses: 3,
        loss_cooldown_minutes: 60,
        ..base.clone()
    };
    let experimental = RiskConfig { risk_per_trade_pct: 1.0, max_daily_loss_pct: 4.0, max_open_positions: 6, max_positions_per_symbol: 2, ..base.clone() };
    let obj = Objectives { enabled: true, daily: Some(Target { value: 1.0, unit: TargetUnit::Percent }), ..Default::default() };
    let mk = |name: &str, kind, account, note: &str, risk: &RiskConfig, objectives: &Objectives| Profile {
        name: name.into(),
        kind,
        account,
        note: note.into(),
        created_ms: now,
        updated_ms: now,
        builtin: true,
        risk: risk.clone(),
        objectives: objectives.clone(),
    };
    vec![
        mk("Prudent (démo)", ProfileKind::Prudent, AccountScope::Demo, "risque 0,25 % par transaction, perte journalière 1 %, 2 positions", &prudent, &obj),
        mk("Équilibré (démo)", ProfileKind::Equilibre, AccountScope::Demo, "réglages par défaut d'AEGIS", &base, &obj),
        mk("Expérimental (démo)", ProfileKind::Experimental, AccountScope::Demo, "DÉMO uniquement: risque 1 %, perte journalière 4 %, 6 positions", &experimental, &Objectives { enabled: false, ..Default::default() }),
        mk("Prudent (réel)", ProfileKind::Prudent, AccountScope::Real, "risque 0,25 % par transaction, perte journalière 1 %, 2 positions", &prudent, &obj),
        mk("Équilibré (réel)", ProfileKind::Equilibre, AccountScope::Real, "réglages par défaut d'AEGIS", &base, &obj),
    ]
}

fn check_name(n: &str) -> Result<String, String> {
    let n = n.trim();
    if n.is_empty() || n.chars().count() > 60 {
        return Err("nom de profil: 1 à 60 caractères".into());
    }
    Ok(n.to_string())
}

// ------------------------------------------------------------------ engine

impl Engine {
    pub(crate) async fn load_profiles(&mut self) {
        let now = now_ms();
        let mut p: Persisted = self.store.kv_get("profiles_state").await.ok().flatten().unwrap_or_default();
        if p.ui_prefs.is_null() {
            p.ui_prefs = json!({ "theme": "aurora" });
        }
        for b in builtin_profiles(now) {
            p.profiles.entry(b.name.clone()).or_insert(b);
        }
        if p.objectives.validate().is_err() {
            self.log("warn", "objectives", "objectifs enregistrés invalides: désactivés".into());
            p.objectives = Objectives::default();
        }
        let offset = p.objectives.day_offset_ms();
        self.profiles.p = p;
        if let Some(acc) = self.accounting.as_mut() {
            acc.day.set_day_offset(if self.profiles.p.objectives.enabled { offset } else { 0 });
        }
        if let Some((_, why)) = &self.profiles.p.exec_pause {
            let w = why.clone();
            self.log("warn", "objectives", format!("nouvelles entrées toujours suspendues après erreurs d'exécution ({w}): reprise manuelle requise"));
        }
        self.persist_profiles().await;
    }

    pub(crate) async fn persist_profiles(&mut self) {
        if let Err(e) = self.store.kv_set("profiles_state", &self.profiles.p).await {
            self.db_failed(&e.to_string());
        }
    }

    /// Record a change in the history (who / what / when / values).
    pub(crate) async fn record_change(&mut self, actor: &str, what: &str, before: &Value, after: &Value, backup_id: Option<String>) {
        let fields = diff_fields(before, after);
        if fields.is_empty() && backup_id.is_none() {
            return;
        }
        self.profiles.p.history.push_front(ChangeEntry { ts_ms: now_ms(), actor: actor.into(), what: what.into(), fields, backup_id });
        self.profiles.p.history.truncate(MAX_HISTORY);
        self.persist_profiles().await;
    }

    fn take_backup(&mut self, actor: &str, reason: &str) -> String {
        let id = new_id("bak");
        self.profiles.p.backups.push_front(Backup {
            backup_id: id.clone(),
            ts_ms: now_ms(),
            actor: actor.into(),
            reason: reason.into(),
            risk: self.risk.config().clone(),
            objectives: self.profiles.p.objectives.clone(),
        });
        self.profiles.p.backups.truncate(MAX_BACKUPS);
        id
    }

    /// Apply a risk configuration (validated, stored with a version, audited).
    async fn apply_risk(&mut self, actor: &str, cfg: RiskConfig) -> Result<i64, String> {
        self.risk.set_config(cfg.clone()).map_err(|e| e.to_string())?;
        let v = self.store.save_risk_config(actor, &serde_json::to_value(&cfg).unwrap_or_default()).await.map_err(|e| format!("configuration appliquée mais non enregistrée: {e}"))?;
        self.audit(actor, "risk_config_changed", serde_json::to_value(&cfg).unwrap_or_default()).await;
        self.shadow_config();
        Ok(v)
    }

    /// Set the objectives. When they are enabled, the Risk Config's own profit goal is
    /// turned off (one goal only, the one the user sees here) — recorded in the history.
    pub(crate) async fn cmd_set_objectives(&mut self, o: Objectives, actor: &str) -> Result<String, String> {
        o.validate()?;
        let before = serde_json::to_value(&self.profiles.p.objectives).unwrap_or_default();
        let backup = self.take_backup(actor, "avant modification des objectifs");
        self.profiles.p.objectives = o.clone();
        let offset = if o.enabled { o.day_offset_ms() } else { 0 };
        if let Some(acc) = self.accounting.as_mut() {
            acc.day.set_day_offset(offset);
        }
        self.persist_accounting().await;
        let mut msg = format!("objectifs enregistrés{}", if o.enabled { "" } else { " (désactivés)" });
        if o.enabled && self.risk.config().daily_goal.enabled {
            let mut rc = self.risk.config().clone();
            let rc_before = serde_json::to_value(&rc).unwrap_or_default();
            rc.daily_goal.enabled = false;
            match self.apply_risk(actor, rc.clone()).await {
                Ok(_) => {
                    self.record_change(actor, "configuration de risque (objectif de la configuration de risque désactivé: les Objectifs le remplacent)", &rc_before, &serde_json::to_value(&rc).unwrap_or_default(), None).await;
                    msg.push_str("; l'objectif de la configuration de risque est désactivé (remplacé par ces objectifs)");
                }
                Err(e) => msg.push_str(&format!("; ATTENTION: objectif de la configuration de risque non désactivé ({e})")),
            }
        }
        // A new boundary or target: alerts may fire again.
        self.profiles.p.notified.clear();
        self.profiles.p.close_proposal = None;
        self.record_change(actor, "objectifs et limites", &before, &serde_json::to_value(&o).unwrap_or_default(), Some(backup)).await;
        self.audit(actor, "objectives_changed", serde_json::to_value(&o).unwrap_or_default()).await;
        self.persist_profiles().await;
        self.log("warn", "objectives", msg.clone());
        Ok(msg)
    }

    /// Resume entries after an execution-error pause; confirm or dismiss a proposed closure.
    pub(crate) async fn cmd_objectives_action(&mut self, action: &str) -> Result<String, String> {
        match action {
            "resume" => {
                let Some((_, why)) = self.profiles.p.exec_pause.take() else { return Err("aucune pause d'exécution en cours".into()) };
                self.profiles.p.exec_errors = 0;
                self.persist_profiles().await;
                self.audit("user", "exec_pause_resumed", json!({ "reason": why })).await;
                self.log("warn", "objectives", format!("reprise manuelle des entrées après la pause ({why})"));
                Ok("entrées reprises (la pause après erreurs d'exécution est levée)".into())
            }
            "confirm_close" => {
                let Some(p) = self.profiles.p.close_proposal.take() else { return Err("aucune fermeture proposée".into()) };
                self.persist_profiles().await;
                let magic = self.cfg.execution.magic;
                let positions: Vec<Position> = self.positions.iter().filter(|x| x.magic == magic && p.tickets.contains(&x.ticket)).cloned().collect();
                let mut done = Vec::new();
                for pos in positions {
                    match self.close_position(&pos, None, &format!("objectif atteint: fermeture confirmée par l'utilisateur ({})", p.reason)).await {
                        Ok(_) => done.push(pos.ticket.to_string()),
                        Err(e) => self.log("error", "objectives", format!("fermeture de {} refusée: {e}", pos.ticket)),
                    }
                }
                self.audit("user", "objective_close_confirmed", json!({ "reason": p.reason, "tickets": done })).await;
                Ok(if done.is_empty() { "aucune position AEGIS à fermer".into() } else { format!("fermeture demandée pour {} (exécution confirmée seulement par le terminal)", done.join(", ")) })
            }
            "dismiss_close" => {
                self.profiles.p.close_proposal.take().ok_or("aucune fermeture proposée")?;
                self.persist_profiles().await;
                self.audit("user", "objective_close_dismissed", json!({})).await;
                Ok("fermeture proposée écartée: les positions restent ouvertes et gérées; les nouvelles entrées restent arrêtées".into())
            }
            _ => Err(format!("action inconnue: {action} (resume, confirm_close, dismiss_close)")),
        }
    }

    /// Why the objectives block new entries now (None = they do not).
    pub(crate) fn objectives_block(&self) -> Option<String> {
        let o = &self.profiles.p.objectives;
        if let Some((since, why)) = &self.profiles.p.exec_pause {
            let m = o.exec_error_pause_minutes as i64;
            if m == 0 {
                return Some(format!("entrées suspendues après erreurs d'exécution ({why}): reprise manuelle requise"));
            }
            let until = since + m * 60_000;
            if now_ms() < until {
                return Some(format!("entrées suspendues après erreurs d'exécution ({why}) jusqu'à {}", format_ts(until)));
            }
        }
        if !o.enabled {
            return None;
        }
        let day = &self.accounting.as_ref()?.day;
        if let Some(limit) = o.max_daily_loss_amount {
            let loss = day_loss(day, self.account.as_ref().map(|a| a.equity));
            if loss >= limit {
                return Some(format!("perte journalière maximale atteinte: {loss:.2} ≥ {limit:.2}"));
            }
        }
        if o.policy != ObjectivePolicy::Notify {
            if let Some(t) = target_statuses(o, day, &self.profiles.p.bases).into_iter().find(|t| t.reached) {
                return Some(format!("{} — politique: {}", t.detail, o.policy.label()));
            }
        }
        None
    }

    /// After each account update: capture the week / month bases, send the objective
    /// alerts once per period, propose a closure (policy "close confirmed").
    pub(crate) async fn objectives_on_account(&mut self, a: &AccountSnapshot) {
        // A timed execution-error pause ends by itself.
        if let Some((since, why)) = self.profiles.p.exec_pause.clone() {
            let m = self.profiles.p.objectives.exec_error_pause_minutes as i64;
            if m > 0 && now_ms() >= since + m * 60_000 {
                self.profiles.p.exec_pause = None;
                self.profiles.p.exec_errors = 0;
                self.persist_profiles().await;
                self.audit("engine", "exec_pause_ended", json!({ "minutes": m, "reason": why })).await;
                self.log("warn", "objectives", format!("fin de la pause de {m} min après erreurs d'exécution: entrées de nouveau possibles"));
            }
        }
        let Some(day) = self.accounting.as_ref().map(|x| x.day.clone()) else { return };
        let mut changed = false;
        // Base of a % target = balance / equity at the start of the first accounting day of
        // the week / month seen by the engine.
        let (bal, eq) = if day.start_balance > 0.0 { (day.start_balance, day.start_equity) } else { (a.balance, a.equity) };
        let b = &mut self.profiles.p.bases;
        if b.week != day.week || b.week_balance <= 0.0 {
            (b.week, b.week_balance, b.week_equity) = (day.week, bal, eq);
            changed = true;
        }
        if b.month != day.month || b.month_balance <= 0.0 {
            (b.month, b.month_balance, b.month_equity) = (day.month, bal, eq);
            changed = true;
        }
        let o = self.profiles.p.objectives.clone();
        if o.enabled {
            for t in target_statuses(&o, &day, &self.profiles.p.bases).into_iter().filter(|t| t.reached) {
                let key = match t.period {
                    Period::Day => format!("day:{}", day.day),
                    Period::Week => format!("week:{}", day.week),
                    Period::Month => format!("month:{}", day.month),
                };
                if self.profiles.p.notified.insert(key) {
                    changed = true;
                    self.alert("info", "objectives", format!("{} — {}", t.detail, o.policy.label()));
                    self.audit("engine", "objective_reached", json!({ "period": t.period, "achieved": t.achieved, "amount": t.amount, "policy": o.policy })).await;
                    if o.policy == ObjectivePolicy::CloseConfirmed && self.profiles.p.close_proposal.is_none() {
                        let magic = self.cfg.execution.magic;
                        let tickets: Vec<i64> = self.positions.iter().filter(|p| p.magic == magic).map(|p| p.ticket).collect();
                        if !tickets.is_empty() {
                            self.alert("warn", "objectives", format!("fermeture de {} position(s) AEGIS proposée: confirmez-la dans Objectifs (rien n'est fermé sans votre accord)", tickets.len()));
                            self.profiles.p.close_proposal = Some(CloseProposal { ts_ms: now_ms(), reason: t.detail.clone(), tickets });
                        }
                    }
                }
            }
            if let Some(limit) = o.max_daily_loss_amount {
                let loss = day_loss(&day, Some(a.equity));
                if loss >= limit && self.profiles.p.notified.insert(format!("loss:{}", day.day)) {
                    changed = true;
                    self.alert("critical", "objectives", format!("perte journalière maximale atteinte ({loss:.2} {} ≥ {limit:.2}): plus aucune nouvelle entrée aujourd'hui", a.currency));
                    self.audit("engine", "daily_loss_amount_reached", json!({ "loss": loss, "limit": limit })).await;
                }
            }
        }
        // Old alert keys are useless once their period is over.
        let keep = [format!("day:{}", day.day), format!("week:{}", day.week), format!("month:{}", day.month), format!("loss:{}", day.day)];
        let before = self.profiles.p.notified.len();
        self.profiles.p.notified.retain(|k| keep.contains(k));
        if changed || before != self.profiles.p.notified.len() {
            self.persist_profiles().await;
        }
    }

    /// An order was rejected / failed: count it; pause new entries at the threshold.
    pub(crate) async fn objectives_on_exec_error(&mut self, what: &str) {
        let limit = self.profiles.p.objectives.pause_after_exec_errors;
        self.profiles.p.exec_errors += 1;
        let n = self.profiles.p.exec_errors;
        if limit > 0 && n >= limit && self.profiles.p.exec_pause.is_none() {
            let why = format!("{n} erreur(s) d'exécution de suite, dernière: {what}");
            self.profiles.p.exec_pause = Some((now_ms(), why.clone()));
            let m = self.profiles.p.objectives.exec_error_pause_minutes;
            self.alert("critical", "execution", format!("nouvelles entrées SUSPENDUES: {why} — {}", if m == 0 { "reprise manuelle dans Objectifs".to_string() } else { format!("pause de {m} min (ou reprise manuelle dans Objectifs)") }));
            self.audit("engine", "exec_pause", json!({ "errors": n, "last": what })).await;
            self.studio_pause_all("erreurs d'exécution").await;
        }
        self.persist_profiles().await;
    }

    /// An order went through: the error streak ends (the pause itself stays until resumed).
    pub(crate) fn objectives_on_exec_ok(&mut self) {
        self.profiles.p.exec_errors = 0;
    }

    // -------------------------------------------------------------- profiles

    fn connected_scope(&self) -> Option<AccountScope> {
        self.account.as_ref().map(|a| if a.trade_mode == AccountTradeMode::Real && self.terminal() != Some(TerminalKind::Simulator) { AccountScope::Real } else { AccountScope::Demo })
    }

    pub(crate) async fn cmd_profile_save(&mut self, name: &str, kind: ProfileKind, account: AccountScope, note: String) -> Result<String, String> {
        let name = check_name(name)?;
        if let Some(p) = self.profiles.p.profiles.get(&name) {
            if p.builtin {
                return Err(format!("« {name} » est un profil fourni par AEGIS: dupliquez-le pour le modifier"));
            }
        } else if self.profiles.p.profiles.len() >= MAX_PROFILES {
            return Err(format!("au plus {MAX_PROFILES} profils"));
        }
        if account == AccountScope::Real && kind == ProfileKind::Experimental {
            return Err("un profil expérimental est réservé au compte DÉMO".into());
        }
        let now = now_ms();
        let before = self.profiles.p.profiles.get(&name).map(|p| serde_json::to_value(p).unwrap_or_default()).unwrap_or(Value::Null);
        let created = self.profiles.p.profiles.get(&name).map(|p| p.created_ms).unwrap_or(now);
        let p = Profile { name: name.clone(), kind, account, note, created_ms: created, updated_ms: now, builtin: false, risk: self.risk.config().clone(), objectives: self.profiles.p.objectives.clone() };
        let after = serde_json::to_value(&p).unwrap_or_default();
        self.profiles.p.profiles.insert(name.clone(), p);
        self.record_change("user", &format!("profil « {name} » enregistré"), &before, &after, None).await;
        self.audit("user", "profile_saved", json!({ "name": name, "kind": kind, "account": account })).await;
        self.persist_profiles().await;
        Ok(format!("profil « {name} » ({}, compte {}) enregistré avec les réglages actuels", kind.label(), account.label()))
    }

    pub(crate) async fn cmd_profile_duplicate(&mut self, name: &str, new_name: &str) -> Result<String, String> {
        let new_name = check_name(new_name)?;
        if self.profiles.p.profiles.contains_key(&new_name) {
            return Err(format!("un profil « {new_name} » existe déjà"));
        }
        let mut p = self.profiles.p.profiles.get(name).cloned().ok_or_else(|| format!("profil « {name} » introuvable"))?;
        let now = now_ms();
        p.name = new_name.clone();
        p.builtin = false;
        if p.kind != ProfileKind::Experimental {
            p.kind = ProfileKind::Personnalise;
        }
        p.created_ms = now;
        p.updated_ms = now;
        p.note = format!("copie de « {name} »");
        self.profiles.p.profiles.insert(new_name.clone(), p);
        self.record_change("user", &format!("profil « {name} » dupliqué en « {new_name} »"), &Value::Null, &json!({ "profil": new_name }), None).await;
        self.persist_profiles().await;
        Ok(format!("profil « {new_name} » créé (copie de « {name} »)"))
    }

    pub(crate) async fn cmd_profile_rename(&mut self, name: &str, new_name: &str) -> Result<String, String> {
        let new_name = check_name(new_name)?;
        if self.profiles.p.profiles.get(name).is_some_and(|p| p.builtin) {
            return Err("un profil fourni par AEGIS ne se renomme pas (dupliquez-le)".into());
        }
        if self.profiles.p.profiles.contains_key(&new_name) {
            return Err(format!("un profil « {new_name} » existe déjà"));
        }
        let mut p = self.profiles.p.profiles.remove(name).ok_or_else(|| format!("profil « {name} » introuvable"))?;
        p.name = new_name.clone();
        p.updated_ms = now_ms();
        self.profiles.p.profiles.insert(new_name.clone(), p);
        self.record_change("user", "profil renommé", &json!({ "nom": name }), &json!({ "nom": new_name }), None).await;
        self.persist_profiles().await;
        Ok(format!("profil « {name} » renommé en « {new_name} »"))
    }

    pub(crate) async fn cmd_profile_delete(&mut self, name: &str) -> Result<String, String> {
        if self.profiles.p.profiles.get(name).is_some_and(|p| p.builtin) {
            return Err("un profil fourni par AEGIS ne se supprime pas".into());
        }
        let p = self.profiles.p.profiles.remove(name).ok_or_else(|| format!("profil « {name} » introuvable"))?;
        self.record_change("user", &format!("profil « {name} » supprimé"), &serde_json::to_value(&p).unwrap_or_default(), &Value::Null, None).await;
        self.persist_profiles().await;
        Ok(format!("profil « {name} » supprimé"))
    }

    /// Apply a profile: backup first, then risk configuration + objectives.
    pub(crate) async fn cmd_profile_apply(&mut self, name: &str) -> Result<String, String> {
        let p = self.profiles.p.profiles.get(name).cloned().ok_or_else(|| format!("profil « {name} » introuvable"))?;
        match (p.account, self.connected_scope()) {
            (AccountScope::Real, Some(AccountScope::Real)) => {}
            (AccountScope::Real, _) => return Err(format!("« {name} » est un profil RÉEL: il ne s'applique que lorsqu'un compte RÉEL est connecté")),
            (AccountScope::Demo, Some(AccountScope::Real)) => return Err(format!("« {name} » est un profil DÉMO: refusé sur le compte RÉEL connecté")),
            (AccountScope::Demo, _) => {}
        }
        p.risk.validate().map_err(|e| e.to_string())?;
        p.objectives.validate()?;
        let before = json!({ "risque": self.risk.config(), "objectifs": self.profiles.p.objectives });
        let backup = self.take_backup("user", &format!("avant application du profil « {name} »"));
        self.apply_risk("user", p.risk.clone()).await?;
        self.profiles.p.objectives = p.objectives.clone();
        let offset = if p.objectives.enabled { p.objectives.day_offset_ms() } else { 0 };
        if let Some(acc) = self.accounting.as_mut() {
            acc.day.set_day_offset(offset);
        }
        self.persist_accounting().await;
        self.profiles.p.notified.clear();
        let after = json!({ "risque": p.risk, "objectifs": p.objectives });
        self.record_change("user", &format!("profil « {name} » appliqué"), &before, &after, Some(backup.clone())).await;
        self.audit("user", "profile_applied", json!({ "name": name, "backup_id": backup })).await;
        self.persist_profiles().await;
        self.log("warn", "profiles", format!("profil « {name} » appliqué (sauvegarde {backup} des réglages précédents)"));
        Ok(format!("profil « {name} » appliqué — réglages précédents sauvegardés ({backup}), restaurables depuis l'historique"))
    }

    pub(crate) fn cmd_profile_compare(&self, a: &str, b: &str) -> Result<String, String> {
        let pa = self.profiles.p.profiles.get(a).ok_or_else(|| format!("profil « {a} » introuvable"))?;
        let pb = self.profiles.p.profiles.get(b).ok_or_else(|| format!("profil « {b} » introuvable"))?;
        let va = json!({ "compte": pa.account, "risque": pa.risk, "objectifs": pa.objectives });
        let vb = json!({ "compte": pb.account, "risque": pb.risk, "objectifs": pb.objectives });
        let d: Vec<Value> = diff_fields(&va, &vb).into_iter().map(|(f, x, y)| json!({ "field": f, "a": x, "b": y })).collect();
        serde_json::to_string(&json!({ "a": a, "b": b, "differences": d })).map_err(|e| e.to_string())
    }

    pub(crate) fn cmd_profile_export(&self, name: &str) -> Result<String, String> {
        let p = self.profiles.p.profiles.get(name).ok_or_else(|| format!("profil « {name} » introuvable"))?;
        serde_json::to_string_pretty(&json!({ "format": "aegis-profile", "format_version": 1, "exported_ms": now_ms(), "engine_version": env!("CARGO_PKG_VERSION"), "profile": p })).map_err(|e| e.to_string())
    }

    pub(crate) async fn cmd_profile_import(&mut self, data: Value) -> Result<String, String> {
        if data.get("format").and_then(Value::as_str) != Some("aegis-profile") {
            return Err("fichier non reconnu (format « aegis-profile » attendu)".into());
        }
        let mut p: Profile = serde_json::from_value(data.get("profile").cloned().unwrap_or(Value::Null)).map_err(|e| format!("profil illisible: {e}"))?;
        p.risk.validate().map_err(|e| e.to_string())?;
        p.objectives.validate()?;
        if p.account == AccountScope::Real && p.kind == ProfileKind::Experimental {
            return Err("un profil expérimental est réservé au compte DÉMO".into());
        }
        // Never overwrites: a free name is chosen.
        let base = check_name(&p.name)?;
        let mut name = format!("{base} (importé)");
        let mut k = 2;
        while self.profiles.p.profiles.contains_key(&name) {
            name = format!("{base} (importé {k})");
            k += 1;
        }
        let now = now_ms();
        p.name = name.clone();
        p.builtin = false;
        p.created_ms = now;
        p.updated_ms = now;
        self.profiles.p.profiles.insert(name.clone(), p);
        self.record_change("user", &format!("profil « {name} » importé"), &Value::Null, &json!({ "profil": name }), None).await;
        self.persist_profiles().await;
        Ok(format!("profil importé sous le nom « {name} » (pas encore appliqué)"))
    }

    pub(crate) async fn cmd_restore_settings(&mut self, backup_id: &str) -> Result<String, String> {
        let b = self.profiles.p.backups.iter().find(|b| b.backup_id == backup_id).cloned().ok_or_else(|| format!("sauvegarde {backup_id} introuvable"))?;
        let before = json!({ "risque": self.risk.config(), "objectifs": self.profiles.p.objectives });
        let new_backup = self.take_backup("user", &format!("avant restauration de {backup_id}"));
        self.apply_risk("user", b.risk.clone()).await?;
        self.profiles.p.objectives = b.objectives.clone();
        let offset = if b.objectives.enabled { b.objectives.day_offset_ms() } else { 0 };
        if let Some(acc) = self.accounting.as_mut() {
            acc.day.set_day_offset(offset);
        }
        self.persist_accounting().await;
        let after = json!({ "risque": b.risk, "objectifs": b.objectives });
        self.record_change("user", &format!("réglages restaurés depuis {backup_id} ({})", b.reason), &before, &after, Some(new_backup.clone())).await;
        self.audit("user", "settings_restored", json!({ "backup_id": backup_id })).await;
        self.persist_profiles().await;
        Ok(format!("réglages du {} restaurés (les réglages remplacés sont eux-mêmes sauvegardés: {new_backup})", format_ts(b.ts_ms)))
    }

    pub(crate) async fn cmd_ui_prefs(&mut self, prefs: Value) -> Result<String, String> {
        let Some(obj) = prefs.as_object() else { return Err("préférences: objet JSON attendu".into()) };
        if prefs.to_string().len() > 16_384 {
            return Err("préférences trop volumineuses".into());
        }
        if let Some(t) = obj.get("theme") {
            if !matches!(t.as_str(), Some("aurora" | "obsidian" | "nexus")) {
                return Err("thème inconnu (aurora, obsidian, nexus)".into());
            }
        }
        let before = self.profiles.p.ui_prefs.clone();
        let mut merged = before.as_object().cloned().unwrap_or_default();
        for (k, v) in obj {
            merged.insert(k.clone(), v.clone());
        }
        let after = Value::Object(merged);
        self.profiles.p.ui_prefs = after.clone();
        self.record_change("user", "préférences d'interface", &before, &after, None).await;
        self.persist_profiles().await;
        Ok("préférences d'interface enregistrées".into())
    }

    // -------------------------------------------------------------- views

    pub(crate) fn profiles_view(&self) -> ProfilesView {
        ProfilesView {
            profiles: self.profiles.p.profiles.values().cloned().collect(),
            history: self.profiles.p.history.iter().take(100).cloned().collect(),
            backups: self.profiles.p.backups.iter().map(|b| json!({ "backup_id": b.backup_id, "ts_ms": b.ts_ms, "actor": b.actor, "reason": b.reason })).collect(),
            ui_prefs: self.profiles.p.ui_prefs.clone(),
        }
    }

    pub(crate) fn objectives_view(&self, now: TimestampMs) -> ObjectivesView {
        let o = &self.profiles.p.objectives;
        let day = self.accounting.as_ref().map(|a| &a.day);
        let targets = day.map(|d| target_statuses(o, d, &self.profiles.p.bases)).unwrap_or_default();
        let equity = self.account.as_ref().map(|a| a.equity);
        let daily_loss = match (o.max_daily_loss_amount, day) {
            (Some(l), Some(d)) => Some((day_loss(d, equity), l)),
            (Some(l), None) => Some((0.0, l)),
            _ => None,
        };
        let mut block_reasons = Vec::new();
        if let Some(b) = self.objectives_block() {
            block_reasons.push(b);
        }
        let account_banner = match (self.account.as_ref(), self.terminal()) {
            (None, _) => "AUCUN COMPTE".to_string(),
            (Some(_), Some(TerminalKind::Simulator)) => "SIMULATEUR".to_string(),
            (Some(a), _) if a.trade_mode == AccountTradeMode::Real => "COMPTE RÉEL".to_string(),
            (Some(_), _) => "COMPTE DÉMO".to_string(),
        };
        let forward = self.studio.launches.iter().any(|l| l.active && l.kind == crate::studio::LaunchKind::Forward);
        let activity_banner = if self.mode.can_execute() { "EXÉCUTION" } else if forward { "SIMULATION" } else { "ANALYSE" }.to_string();
        let kill = self.risk.kill_state().active;
        let rc = self.risk.config();
        let risk_halt = self.accounting.as_ref().and_then(|a| {
            let net_pct = equity.map(|e| a.day.net_pnl_pct(e));
            let goal = aegis_risk::goal_status(&rc.daily_goal, &a.day);
            self.daily_halt(rc, Some(&a.day), net_pct, Some(&goal), now)
        });
        let (execution_banner, execution_detail) = if !self.mode.can_execute() {
            ("EXÉCUTION SUSPENDUE".to_string(), format!("mode {}: aucun ordre n'est envoyé", self.mode.label()))
        } else if kill {
            ("EXÉCUTION SUSPENDUE".to_string(), "arrêt d'urgence actif".to_string())
        } else if let Some(b) = block_reasons.first().cloned().or(risk_halt) {
            ("EXÉCUTION SUSPENDUE".to_string(), b)
        } else {
            ("EXÉCUTION ACTIVE".to_string(), format!("mode {}", self.mode.label()))
        };
        ObjectivesView {
            objectives: o.clone(),
            targets,
            currency: self.account.as_ref().map(|a| a.currency.clone()).unwrap_or_default(),
            daily_loss,
            realized_net: day.map(|d| d.realized_net()).unwrap_or(0.0),
            realized_gross: day.map(|d| d.realized_gross).unwrap_or(0.0),
            floating: self.positions.iter().map(|p| p.floating()).sum(),
            costs: day.map(|d| json!({ "commissions": d.commissions, "swaps": d.swaps, "fees": d.fees, "spread_estimated": d.spread_cost_est, "slippage": d.slippage_cost, "total": d.total_costs() })).unwrap_or(Value::Null),
            blocks_entries: !block_reasons.is_empty(),
            block_reasons,
            exec_errors: self.profiles.p.exec_errors,
            exec_pause: self.profiles.p.exec_pause.clone(),
            close_proposal: self.profiles.p.close_proposal.clone(),
            next_reset_ms: Some(aegis_risk::next_reset_ms(now, day.map(|d| d.day_offset_ms).unwrap_or(0))),
            account_banner,
            activity_banner,
            execution_banner,
            execution_detail,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deal(ts: i64, profit: f64, commission: f64) -> Deal {
        Deal { deal_ticket: 1, position_ticket: 1, symbol: "EURUSD".into(), side: Side::Buy, volume: 0.01, price: 1.1, profit, swap: 0.0, commission, fee: 0.0, ts_ms: ts, comment: String::new(), origin: String::new() }
    }

    #[test]
    fn targets_in_amount_and_percent_gross_and_net() {
        let t0 = 1_793_577_600_000; // Monday 2026-11-02 00:00 UTC
        let mut day = DayStats::new(t0, 1_000.0, 1_000.0);
        day.on_deal(&deal(t0 + 1_000, 12.0, -2.0));
        let o = Objectives {
            enabled: true,
            daily: Some(Target { value: 1.0, unit: TargetUnit::Percent }),
            weekly: Some(Target { value: 50.0, unit: TargetUnit::Amount }),
            include_costs: true,
            ..Default::default()
        };
        let s = target_statuses(&o, &day, &PeriodBases::default());
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].amount, 10.0, "1 % of 1000");
        assert_eq!(s[0].achieved, 10.0, "net = 12 − 2");
        assert!(s[0].reached);
        assert!(!s[1].reached && s[1].remaining == 40.0);
        let gross = Objectives { include_costs: false, ..o };
        assert_eq!(target_statuses(&gross, &day, &PeriodBases::default())[0].achieved, 12.0);
    }

    #[test]
    fn validation_and_diff() {
        assert!(Objectives { reset_hour: 24, ..Default::default() }.validate().is_err());
        assert!(Objectives { daily: Some(Target { value: -1.0, unit: TargetUnit::Amount }), ..Default::default() }.validate().is_err());
        assert!(Objectives { max_daily_loss_amount: Some(0.0), ..Default::default() }.validate().is_err());
        assert!(Objectives::default().validate().is_ok());
        let d = diff_fields(&json!({ "a": 1, "b": { "c": 2, "d": 3 } }), &json!({ "a": 1, "b": { "c": 5, "d": 3 }, "e": true }));
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].0, "b.c");
        assert_eq!(d[1].0, "e");
    }

    #[test]
    fn builtin_profiles_are_valid_and_separated() {
        let p = builtin_profiles(0);
        assert!(p.iter().all(|p| p.risk.validate().is_ok() && p.objectives.validate().is_ok()));
        assert!(p.iter().filter(|p| p.kind == ProfileKind::Experimental).all(|p| p.account == AccountScope::Demo));
        assert!(p.iter().any(|p| p.account == AccountScope::Real));
    }

    #[test]
    fn daily_loss_counts_floating() {
        let day = DayStats::new(0, 1_000.0, 1_000.0);
        assert_eq!(day_loss(&day, Some(970.0)), 30.0);
        assert_eq!(day_loss(&day, Some(1_020.0)), 0.0);
    }
}
