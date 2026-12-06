//! AI ASSISTANT — a French assistant with explicit intents, inside the engine.
//!
//! It answers from the engine's REAL state (positions, launches and their last explained
//! evaluation, forward-test results, closed trades, objectives, logged MT5 errors, day
//! statistics). It invents nothing: when it does not know, it says so. It is not a
//! language model: it recognises intents by keywords and says which one it understood.
//!
//! Every change it could make (create a strategy from a sentence, set an objective,
//! launch / pause / stop a strategy) comes back as a PROPOSAL the user confirms or cancels;
//! a confirmed proposal goes through the same commands as the interface (same checks,
//! same audit). It never launches on a REAL account (that needs the confirmation phrase
//! typed in the launch dialog).

use crate::engine::Engine;
use crate::profiles::{Objectives, Target, TargetUnit};
use crate::studio::LaunchKind;
use aegis_tick::named;
use aegis_tick::nl::normalize;
use aegis_types::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};

const PROPOSAL_TTL_MS: i64 = 10 * 60_000;
const MAX_MESSAGES: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantMessage {
    pub ts_ms: TimestampMs,
    /// "user" or "assistant".
    pub role: String,
    pub text: String,
    /// Intent recognised for a user message ("positions", "pourquoi_attend", …).
    #[serde(default)]
    pub intent: Option<String>,
    /// Proposal attached to an assistant answer (to confirm or cancel).
    #[serde(default)]
    pub action_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProposedAction {
    SaveStrategy { name: String, params: Value },
    SetObjectives { objectives: Objectives },
    Launch { id: String, kind: LaunchKind, symbols: Vec<String> },
    PauseLaunch { launch_id: String, paused: bool },
    StopLaunch { launch_id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingAction {
    pub action_id: String,
    pub created_ms: TimestampMs,
    pub summary: String,
    pub action: ProposedAction,
}

#[derive(Default)]
pub(crate) struct AssistantState {
    pub messages: VecDeque<AssistantMessage>,
    pub pending: BTreeMap<String, PendingAction>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AssistantView {
    pub messages: Vec<AssistantMessage>,
    pub pending: Vec<PendingAction>,
    /// What the assistant can do (shown as suggestions).
    pub capabilities: Vec<String>,
}

pub fn capabilities() -> Vec<String> {
    [
        "« quelles positions sont ouvertes ? »",
        "« pourquoi V2 attend ? » (ou toute stratégie lancée)",
        "« compare V1 et V2 »",
        "« crée une stratégie qui achète quand la vitesse des ticks est forte et le spread faible »",
        "« quel est mon objectif du jour ? » / « fixe un objectif journalier de 20 » / « objectif hebdomadaire de 2 % »",
        "« quelles erreurs MT5 ? »",
        "« statistiques du jour »",
        "« lance V2 en démo sur EURUSD » / « mets en pause V2 » / « arrête V2 »",
        "« état » (mode, compte, exécution)",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn has(n: &str, words: &[&str]) -> bool {
    words.iter().any(|w| n.contains(w))
}

/// First number of the text ("20", "1,5", "2.5").
fn first_number(n: &str) -> Option<f64> {
    let mut cur = String::new();
    for c in n.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() || ((c == ',' || c == '.') && !cur.is_empty()) {
            cur.push(if c == ',' { '.' } else { c });
        } else if !cur.is_empty() {
            let t = cur.trim_end_matches('.');
            if let Ok(v) = t.parse::<f64>() {
                return Some(v);
            }
            cur.clear();
        }
    }
    None
}

/// Strategy ids mentioned in a normalized text: "v1".."v6", then saved names / ids.
fn mentioned_strategies(n: &str, defs: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    let ids = [named::V1, named::V2, named::V3, named::V4, named::V5, named::V6];
    for (i, id) in ids.iter().enumerate() {
        let tag = format!("v{}", i + 1);
        let found = n.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == tag);
        if found {
            out.push(id.to_string());
        }
    }
    for (id, name) in defs {
        if out.contains(id) {
            continue;
        }
        let nn = normalize(name);
        if (nn.len() >= 4 && n.contains(&nn)) || n.contains(&normalize(id)) {
            out.push(id.clone());
        }
    }
    out
}

fn fmt_money(v: f64, cur: &str) -> String {
    format!("{v:+.2} {cur}")
}

impl Engine {
    pub(crate) fn assistant_view(&self) -> AssistantView {
        AssistantView {
            messages: self.assistant.messages.iter().cloned().collect(),
            pending: self.assistant.pending.values().cloned().collect(),
            capabilities: capabilities(),
        }
    }

    fn assistant_say(&mut self, text: String, action_id: Option<String>) {
        self.assistant.messages.push_back(AssistantMessage { ts_ms: now_ms(), role: "assistant".into(), text, intent: None, action_id });
        while self.assistant.messages.len() > MAX_MESSAGES {
            self.assistant.messages.pop_front();
        }
    }

    fn assistant_propose(&mut self, summary: String, action: ProposedAction) -> String {
        let id = new_id("act");
        self.assistant.pending.insert(id.clone(), PendingAction { action_id: id.clone(), created_ms: now_ms(), summary: summary.clone(), action });
        self.assistant_say(format!("PROPOSITION (à confirmer, rien n'est fait sans votre accord): {summary}"), Some(id.clone()));
        id
    }

    pub(crate) async fn assistant_message(&mut self, message: &str) -> Result<String, String> {
        let text = message.trim();
        if text.is_empty() {
            return Err("message vide".into());
        }
        if text.chars().count() > 4_000 {
            return Err("message trop long (4 000 caractères au plus)".into());
        }
        let now = now_ms();
        self.assistant.pending.retain(|_, p| now - p.created_ms < PROPOSAL_TTL_MS);
        let n = normalize(text);
        let intent = self.assistant_intent(&n);
        self.assistant.messages.push_back(AssistantMessage { ts_ms: now, role: "user".into(), text: text.to_string(), intent: Some(intent.to_string()), action_id: None });
        let answer = match intent {
            "creer_strategie" => self.ai_create_strategy(text),
            "objectif_fixer" => self.ai_set_objective(&n),
            "lancer" => self.ai_launch(&n),
            "pause" => self.ai_pause_stop(&n, true),
            "arreter" => self.ai_pause_stop(&n, false),
            "pourquoi_attend" => self.ai_why_waiting(&n),
            "comparer" => self.ai_compare(&n),
            "positions" => self.ai_positions(),
            "objectif" => self.ai_objectives(),
            "erreurs" => self.ai_errors(),
            "statistiques" => self.ai_stats(),
            "etat" => self.ai_state(),
            "aide" => format!("Je lis l'état réel du moteur et je propose des changements que vous confirmez. Exemples:\n- {}", capabilities().join("\n- ")),
            _ => format!("Je n'ai pas reconnu la demande (je fonctionne par intentions, pas comme un modèle de langage). Exemples:\n- {}", capabilities().join("\n- ")),
        };
        if !answer.is_empty() {
            self.assistant_say(answer.clone(), None);
        }
        self.audit("user", "assistant_message", json!({ "intent": intent, "chars": text.chars().count() })).await;
        Ok(if answer.is_empty() { "proposition préparée".into() } else { answer })
    }

    fn assistant_intent(&self, n: &str) -> &'static str {
        let create = has(n, &["cree une strat", "creer une strat", "cree moi une strat", "nouvelle strategie", "fais une strategie", "construis une strategie", "cree une regle"]);
        if create {
            return "creer_strategie";
        }
        if has(n, &["objectif"]) && has(n, &["fixe", "mets", "regle", "definis", "change", "modifie", "met un", "objectif de"]) && first_number(n).is_some() {
            return "objectif_fixer";
        }
        if has(n, &["lance ", "lancer ", "demarre", "active la strategie"]) {
            return "lancer";
        }
        if has(n, &["pause", "suspend"]) && !has(n, &["pourquoi"]) {
            return "pause";
        }
        if has(n, &["arrete", "stoppe", "stop ", "coupe "]) && !has(n, &["pourquoi", "stop loss", "stop-loss"]) {
            return "arreter";
        }
        if has(n, &["pourquoi"]) && has(n, &["attend", "n entre pas", "ne prend pas", "ne trade pas", "pas de trade", "aucun trade", "bloque", "n achete pas", "ne vend pas", "wait"]) {
            return "pourquoi_attend";
        }
        if has(n, &["compare", "comparaison", "difference entre", "meilleure strat"]) {
            return "comparer";
        }
        if has(n, &["position"]) {
            return "positions";
        }
        if has(n, &["objectif", "cible du jour", "but du jour"]) {
            return "objectif";
        }
        if has(n, &["erreur", "mt5", "rejet", "connexion", "deconnect"]) {
            return "erreurs";
        }
        if has(n, &["statist", "resultat", "bilan", "performance", "gain", "perte", "stats"]) {
            return "statistiques";
        }
        if has(n, &["etat", "mode", "compte", "statut", "status"]) {
            return "etat";
        }
        if has(n, &["aide", "help", "que sais tu", "que peux tu", "bonjour", "salut"]) {
            return "aide";
        }
        "inconnu"
    }

    fn defs_list(&self) -> Vec<(String, String)> {
        self.studio.defs.values().map(|d| (d.id.clone(), d.name.clone())).collect()
    }

    fn known_symbols_in(&self, n: &str) -> Vec<String> {
        let mut all: Vec<String> = self.specs.keys().cloned().chain(self.tick.symbols.keys().cloned()).collect();
        all.sort();
        all.dedup();
        all.into_iter().filter(|s| n.split(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_').any(|w| w == normalize(s))).collect()
    }

    // -------------------------------------------------------------- read-only answers

    fn ai_positions(&self) -> String {
        if self.positions.is_empty() {
            return "Aucune position ouverte sur le compte connecté.".into();
        }
        let magic = self.cfg.execution.magic;
        let cur = self.account.as_ref().map(|a| a.currency.clone()).unwrap_or_default();
        let mut lines = vec![format!("{} position(s) ouverte(s):", self.positions.len())];
        for p in &self.positions {
            let who = if p.magic == magic {
                match self.tick.ticket_meta.get(&p.ticket) {
                    Some(m) => format!("AEGIS, {}{}{}", m.strategy_id, m.launch_id.as_ref().map(|l| format!(", lancement {l}")).unwrap_or_default(), m.sub_strategy.as_ref().map(|s| format!(", V6 → {s}")).unwrap_or_default()),
                    None => "AEGIS".into(),
                }
            } else {
                "hors AEGIS (manuelle ou autre EA)".into()
            };
            lines.push(format!(
                "- #{} {} {} {} lot(s) à {} — stop {} / cible {} — résultat flottant {} ({who})",
                p.ticket,
                p.symbol,
                p.side,
                p.volume,
                p.price_open,
                if p.sl > 0.0 { p.sl.to_string() } else { "aucun".into() },
                if p.tp > 0.0 { p.tp.to_string() } else { "aucune".into() },
                fmt_money(p.floating(), &cur)
            ));
        }
        lines.join("\n")
    }

    fn ai_why_waiting(&self, n: &str) -> String {
        let ids = mentioned_strategies(n, &self.defs_list());
        let launches: Vec<&crate::studio::Launch> = self.studio.launches.iter().filter(|l| l.active && (ids.is_empty() || ids.contains(&l.strategy_id))).collect();
        if launches.is_empty() {
            return match ids.first() {
                Some(id) => format!("{id} n'est pas lancée: une stratégie qui n'est pas lancée n'est pas évaluée par le Studio, elle ne peut donc ni attendre ni entrer. Lancez-la (forward, démo) pour la voir travailler."),
                None => "Aucune stratégie lancée pour l'instant. Précisez laquelle (ex.: « pourquoi V2 attend ? »).".into(),
            };
        }
        let mut lines = Vec::new();
        for l in launches {
            let rows: Vec<&crate::studio::StudioSignal> = self.studio.runners.iter().filter(|((lid, _), _)| lid == &l.launch_id).filter_map(|(_, r)| r.last.as_ref()).collect();
            if rows.is_empty() {
                lines.push(format!("{} ({}, {}): aucune évaluation encore — aucun tick reçu sur {} depuis le lancement.", l.strategy_name, l.launch_id, l.kind.label(), l.symbols.join(", ")));
                continue;
            }
            for s in rows {
                let mut t = format!("{} sur {} — dernier état {} (à {}){}:", l.strategy_name, s.symbol, s.state.label(), format_ts(s.ts_ms), if l.paused { ", lancement SUSPENDU" } else { "" });
                for r in &s.reasons {
                    t.push_str(&format!("\n  • {r}"));
                }
                for r in s.rejections.iter().take(8) {
                    t.push_str(&format!("\n  ✗ {r}"));
                }
                t.push_str(&format!("\n  données: {}; spread {:.1} pts; régime {}", s.data_quality, s.spread_points, s.regime));
                lines.push(t);
            }
        }
        lines.join("\n")
    }

    fn ai_compare(&self, n: &str) -> String {
        let mut ids = mentioned_strategies(n, &self.defs_list());
        if ids.len() < 2 {
            ids = vec![named::V1.to_string(), named::V2.to_string()];
        }
        let cur = self.account.as_ref().map(|a| a.currency.clone()).unwrap_or_default();
        let mut lines = vec!["Comparaison sur les données réellement enregistrées (aucune estimation):".to_string()];
        for id in ids.iter().take(4) {
            let name = self.studio.defs.get(id).map(|d| format!("{} v{}", d.name, d.version)).unwrap_or_else(|| id.clone());
            let mut parts = Vec::new();
            match self.studio.recent.get(id) {
                Some(q) if !q.is_empty() => {
                    let wins = q.iter().filter(|x| **x > 0.0).count();
                    parts.push(format!("{} transaction(s) fermée(s) chez le broker, {} gagnante(s), total {}", q.len(), wins, fmt_money(q.iter().sum(), &cur)));
                }
                _ => parts.push("aucune transaction fermée chez le broker".into()),
            }
            let fw: Vec<&crate::studio::ForwardResult> = self.studio.launches.iter().filter(|l| &l.strategy_id == id).filter_map(|l| self.studio.forward.get(&l.launch_id)).collect();
            let (t, w, pts) = fw.iter().fold((0u32, 0u32, 0.0f64), |a, f| (a.0 + f.trades, a.1 + f.wins, a.2 + f.net_points));
            if t > 0 {
                parts.push(format!("forward (simulation): {t} transaction(s), {w} gagnante(s), {pts:+.1} pts nets"));
            } else {
                parts.push("aucun forward test".into());
            }
            let ev: Vec<String> = self.evidence.values().filter(|e| &e.strategy_id == id).map(|e| format!("{} {}: {} transactions hors échantillon, net {:+.2}{}", e.symbol, e.timeframe, e.trades, e.net, e.win_probability.map(|p| format!(", borne basse de réussite {:.0} %", p * 100.0)).unwrap_or_default())).collect();
            if ev.is_empty() {
                parts.push("aucun backtest tick enregistré".into());
            } else {
                parts.push(format!("backtests: {}", ev.join("; ")));
            }
            lines.push(format!("- {name}: {}", parts.join(" — ")));
        }
        lines.push("Peu de transactions = comparaison peu fiable; un résultat passé ne garantit rien.".into());
        lines.join("\n")
    }

    fn ai_objectives(&self) -> String {
        let v = self.objectives_view(now_ms());
        let o = &v.objectives;
        if !o.enabled {
            let g = &self.risk.config().daily_goal;
            return format!(
                "Aucun objectif configuré dans Objectifs.{} Exemple: « fixe un objectif journalier de 20 » ou « objectif journalier de 1 % ».",
                if g.enabled { format!(" L'objectif {} de la configuration de risque est actif: {:.2} ({}).", g.period.label(), g.amount, g.basis.label()) } else { String::new() }
            );
        }
        let mut lines: Vec<String> = v.targets.iter().map(|t| t.detail.clone()).collect();
        if lines.is_empty() {
            lines.push("objectifs activés sans montant (aucun compte connecté ou aucune cible définie)".into());
        }
        if let Some((loss, lim)) = v.daily_loss {
            lines.push(format!("perte du jour {loss:.2} / limite {lim:.2}"));
        }
        lines.push(format!("politique: {}; remise à zéro à {} h (UTC{:+}){}", o.policy.label(), o.reset_hour, o.tz_offset_minutes as f64 / 60.0, v.next_reset_ms.map(|t| format!(", prochaine: {}", format_ts(t))).unwrap_or_default()));
        if v.blocks_entries {
            lines.push(format!("NOUVELLES ENTRÉES BLOQUÉES: {}", v.block_reasons.join("; ")));
        }
        lines.push("Un objectif est une cible, pas une promesse: il ne fait qu'arrêter les entrées.".into());
        lines.join("\n")
    }

    fn ai_errors(&self) -> String {
        let rows: Vec<String> = self
            .logs
            .iter()
            .rev()
            .filter(|l| (l.level == "error" || l.level == "warn") && matches!(l.source.as_str(), "execution" | "bridge" | "terminal" | "account" | "mt5" | "connection" | "guardian"))
            .take(10)
            .map(|l| format!("- {} [{}] {}", format_ts(l.ts_ms), l.source, l.text))
            .collect();
        let conn = match &self.conn {
            Some(c) => format!("Terminal connecté (compte {}, depuis {}).", c.info.login, format_ts(c.connected_ms)),
            None => "Aucun terminal MT5 connecté.".into(),
        };
        let pause = self.profiles.p.exec_pause.as_ref().map(|(_, w)| format!("\nENTRÉES SUSPENDUES après erreurs d'exécution: {w} (reprise manuelle dans Objectifs).")).unwrap_or_default();
        if rows.is_empty() {
            format!("{conn} Aucune erreur d'exécution ni de connexion dans le journal récent.{pause}")
        } else {
            format!("{conn} Dernières erreurs / alertes d'exécution et de connexion:\n{}{pause}", rows.join("\n"))
        }
    }

    fn ai_stats(&self) -> String {
        let Some(acc) = self.accounting.as_ref() else { return "Aucun compte connecté depuis le démarrage: pas de statistiques du jour.".into() };
        let d = &acc.day;
        let cur = self.account.as_ref().map(|a| a.currency.clone()).unwrap_or_default();
        let floating: f64 = self.positions.iter().map(|p| p.floating()).sum();
        let counts: Vec<String> = self.studio.counts.iter().map(|(k, v)| format!("{k} {v}")).collect();
        format!(
            "Journée comptable en cours: {} transaction(s) fermée(s), {} gagnante(s); résultat brut {}, net {} (commissions {:.2}, swaps {:.2}, frais {:.2}); flottant {}; {} entrée(s) envoyée(s).\nSemaine: net {}. Mois: net {}.{}",
            d.closed_trades,
            d.winning_trades,
            fmt_money(d.realized_gross, &cur),
            fmt_money(d.realized_net(), &cur),
            d.commissions,
            d.swaps,
            d.fees,
            fmt_money(floating, &cur),
            d.entries_sent,
            fmt_money(d.week_net, &cur),
            fmt_money(d.month_net, &cur),
            if counts.is_empty() { String::new() } else { format!("\nÉvaluations du Studio depuis le démarrage: {}.", counts.join(", ")) }
        )
    }

    fn ai_state(&self) -> String {
        let v = self.objectives_view(now_ms());
        let launches: Vec<String> = self.studio.launches.iter().filter(|l| l.active).map(|l| format!("{} en {} sur {}{}", l.strategy_name, l.kind.label(), l.symbols.join(", "), if l.paused { " (suspendue)" } else { "" })).collect();
        format!(
            "{} — {} — {} ({}). Mode {}.{}{}",
            v.account_banner,
            v.activity_banner,
            v.execution_banner,
            v.execution_detail,
            self.mode.label(),
            self.account.as_ref().map(|a| format!(" Compte {} ({}), solde {:.2} {}, fonds propres {:.2}.", a.login, a.server, a.balance, a.currency, a.equity)).unwrap_or_default(),
            if launches.is_empty() { " Aucun lancement actif.".to_string() } else { format!(" Lancements actifs: {}.", launches.join("; ")) }
        )
    }

    // -------------------------------------------------------------- proposals

    fn ai_create_strategy(&mut self, text: &str) -> String {
        let p = aegis_tick::nl::parse_strategy(text);
        let mut t = vec![format!("Stratégie proposée « {} »:", p.spec.name)];
        t.extend(p.rules.iter().map(|r| format!("  • {r}")));
        if !p.assumptions.is_empty() {
            t.push(format!("Hypothèses (valeurs choisies par défaut): {}", p.assumptions.join("; ")));
        }
        if !p.unrecognized.is_empty() {
            t.push(format!("NON COMPRIS (ignoré): {}", p.unrecognized.join("; ")));
        }
        let lint = p.spec.lint();
        if !lint.is_empty() {
            t.push(format!("Contrôle de logique: {}", lint.join("; ")));
        }
        if p.validation != "ok" {
            t.push(format!("Validation refusée: {} — reformulez ou utilisez le Strategy Builder.", p.validation));
            return t.join("\n");
        }
        let params = serde_json::to_value(&p.spec).unwrap_or_default();
        self.assistant_say(t.join("\n"), None);
        self.assistant_propose(format!("enregistrer la stratégie « {} » (version 1, non lancée)", p.spec.name), ProposedAction::SaveStrategy { name: p.spec.name.clone(), params });
        String::new()
    }

    fn ai_set_objective(&mut self, n: &str) -> String {
        let Some(v) = first_number(n) else { return "Quel montant? Exemple: « fixe un objectif journalier de 20 ».".into() };
        let unit = if n.contains('%') || has(n, &["pour cent", "pourcent", "pct"]) { TargetUnit::Percent } else { TargetUnit::Amount };
        let mut o = self.profiles.p.objectives.clone();
        o.enabled = true;
        let t = Some(Target { value: v, unit });
        let period = if has(n, &["hebdo", "semaine"]) {
            o.weekly = t;
            "hebdomadaire"
        } else if has(n, &["mensuel", "mois"]) {
            o.monthly = t;
            "mensuel"
        } else {
            o.daily = t;
            "journalier"
        };
        if let Err(e) = o.validate() {
            return format!("Objectif refusé: {e}");
        }
        let cur = self.account.as_ref().map(|a| a.currency.clone()).unwrap_or_else(|| "devise du compte".into());
        let what = if unit == TargetUnit::Percent { format!("{v} % du solde de début de période") } else { format!("{v:.2} {cur}") };
        self.assistant_propose(
            format!("objectif {period} = {what} ({}, politique: {})", if o.include_costs { "net, coûts inclus" } else { "brut" }, o.policy.label()),
            ProposedAction::SetObjectives { objectives: o },
        );
        String::new()
    }

    fn ai_launch(&mut self, n: &str) -> String {
        let ids = mentioned_strategies(n, &self.defs_list());
        let Some(id) = ids.first().cloned() else { return "Quelle stratégie lancer? Exemple: « lance V2 en démo sur EURUSD ».".into() };
        if has(n, &["reel", "real", "live"]) {
            return "Je ne lance jamais une stratégie sur un compte RÉEL: utilisez le dialogue de lancement (il demande la phrase de confirmation avec votre numéro de compte et une durée).".into();
        }
        let kind = if has(n, &["demo"]) { LaunchKind::Demo } else { LaunchKind::Forward };
        let mut symbols = self.known_symbols_in(n);
        if symbols.is_empty() {
            symbols = self.tick.symbols.keys().take(1).cloned().collect();
        }
        if symbols.is_empty() {
            return "Aucun instrument connu: connectez le terminal (ou le simulateur) puis précisez le symbole.".into();
        }
        let name = self.studio.defs.get(&id).map(|d| format!("{} v{}", d.name, d.version)).unwrap_or(id.clone());
        let summary = format!("lancer {name} en {} sur {}{}", kind.label(), symbols.join(", "), if kind == LaunchKind::Forward { " (aucun ordre: positions simulées)" } else { " (ordres sur le compte DÉMO, limites et Risk Guardian actifs; exige une autorisation DÉMO déjà active — l'assistant n'en crée jamais)" });
        self.assistant_propose(summary, ProposedAction::Launch { id, kind, symbols });
        String::new()
    }

    fn ai_pause_stop(&mut self, n: &str, pause: bool) -> String {
        let ids = mentioned_strategies(n, &self.defs_list());
        let resume = pause && has(n, &["reprend", "relance la pause", "fin de pause", "leve la pause"]);
        let targets: Vec<crate::studio::Launch> = self.studio.launches.iter().filter(|l| l.active && (ids.is_empty() || ids.contains(&l.strategy_id))).cloned().collect();
        if targets.is_empty() {
            return "Aucun lancement actif correspondant.".into();
        }
        if ids.is_empty() && targets.len() > 1 {
            return format!("Plusieurs lancements actifs: précisez la stratégie ({}).", targets.iter().map(|l| l.strategy_name.clone()).collect::<Vec<_>>().join(", "));
        }
        for l in targets {
            if pause {
                self.assistant_propose(format!("{} le lancement {} ({}, {})", if resume { "reprendre" } else { "suspendre" }, l.launch_id, l.strategy_name, l.kind.label()), ProposedAction::PauseLaunch { launch_id: l.launch_id.clone(), paused: !resume });
            } else {
                self.assistant_propose(format!("arrêter le lancement {} ({}, {}) — les positions ouvertes restent gérées", l.launch_id, l.strategy_name, l.kind.label()), ProposedAction::StopLaunch { launch_id: l.launch_id.clone() });
            }
        }
        String::new()
    }

    pub(crate) async fn assistant_confirm(&mut self, action_id: &str) -> Result<String, String> {
        let now = now_ms();
        let p = self.assistant.pending.remove(action_id).ok_or("proposition introuvable ou déjà traitée")?;
        if now - p.created_ms >= PROPOSAL_TTL_MS {
            self.assistant_say(format!("La proposition « {} » a expiré (10 min): redemandez-la.", p.summary), None);
            return Err("proposition expirée".into());
        }
        let r = match p.action.clone() {
            ProposedAction::SaveStrategy { name, params } => self.cmd_strategy_save(None, Some(name), None, params, "créée par l'assistant (confirmée)".into(), "user (assistant)").await,
            ProposedAction::SetObjectives { objectives } => self.cmd_set_objectives(objectives, "user (assistant)").await,
            ProposedAction::Launch { id, kind, symbols } => {
                if kind == LaunchKind::Real {
                    Err("lancement réel refusé par l'assistant".into())
                } else {
                    self.cmd_launch(None, &id, kind, symbols, false, "lancé depuis l'assistant (confirmé)".into(), "user (assistant)").await
                }
            }
            ProposedAction::PauseLaunch { launch_id, paused } => self.cmd_launch_pause(&launch_id, paused).await,
            ProposedAction::StopLaunch { launch_id } => self.cmd_launch_stop(&launch_id, "arrêt confirmé depuis l'assistant", "user").await,
        };
        self.audit("user", "assistant_confirmed", json!({ "action_id": action_id, "summary": p.summary, "ok": r.is_ok() })).await;
        self.assistant_say(
            match &r {
                Ok(m) => format!("Fait: {m}"),
                Err(e) => format!("Refusé: {e}"),
            },
            None,
        );
        r
    }

    pub(crate) fn assistant_cancel(&mut self, action_id: &str) -> Result<String, String> {
        let p = self.assistant.pending.remove(action_id).ok_or("proposition introuvable ou déjà traitée")?;
        self.assistant_say(format!("Annulé: {}", p.summary), None);
        Ok("proposition annulée".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_strategy_mentions() {
        assert_eq!(first_number("objectif journalier de 20"), Some(20.0));
        assert_eq!(first_number("objectif de 1,5 %"), Some(1.5));
        assert_eq!(first_number("rien"), None);
        let defs = vec![("custom_vitesse".to_string(), "Vitesse forte".to_string())];
        assert_eq!(mentioned_strategies("compare v1 et v2", &defs), vec![named::V1.to_string(), named::V2.to_string()]);
        assert_eq!(mentioned_strategies("pourquoi vitesse forte attend", &defs), vec!["custom_vitesse".to_string()]);
        assert!(mentioned_strategies("v12", &defs).is_empty(), "v12 is not V1");
    }
}
