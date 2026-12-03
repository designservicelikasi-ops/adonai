//! AEGIS 3.0 News Intelligence inside the engine: scheduled connectors (rate limited,
//! with back-off), analysis, persistence, shock detection feeding the trading risk
//! filter, and the study of real market reactions (ticks) after important news.

use crate::command::Internal;
use crate::engine::Engine;
use aegis_news::intel::{self, CalendarEntry, ConnectorConfig, FetchError, FetchOutcome, NewsStore, Shock, ShockConfig};
use aegis_tick::RichTick;
use aegis_types::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashSet, VecDeque};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NewsIntelSection {
    pub enabled: bool,
    pub connectors: Vec<ConnectorConfig>,
    pub shock: ShockConfig,
    /// Items kept in memory (hours); everything stays in the database.
    pub keep_hours: i64,
    /// Study market reactions to important news from the tick archive.
    pub study_reactions: bool,
    /// Minimum cluster importance to study its market reaction.
    pub reaction_min_importance: f64,
}

impl Default for NewsIntelSection {
    fn default() -> Self {
        NewsIntelSection { enabled: true, connectors: intel::default_connectors(), shock: ShockConfig::default(), keep_hours: 72, study_reactions: true, reaction_min_importance: 0.55 }
    }
}

impl NewsIntelSection {
    pub fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        for c in &self.connectors {
            if !ids.insert(c.id.clone()) {
                return Err(format!("news_intel: connector id `{}` used twice", c.id));
            }
            if !c.url.starts_with("https://") {
                return Err(format!("news_intel: connector `{}` must use https://", c.id));
            }
            if !(1..=1_440).contains(&c.refresh_minutes) {
                return Err(format!("news_intel: connector `{}` refresh_minutes must be within 1..1440", c.id));
            }
        }
        if !(1..=24 * 30).contains(&self.keep_hours) {
            return Err("news_intel.keep_hours must be within 1..720".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConnectorStatus {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub tier: String,
    pub enabled: bool,
    /// ok, error, configuration_required, rate_limited, refused, disabled, pending, stale
    pub state: String,
    pub last_attempt_ms: Option<TimestampMs>,
    pub last_ok_ms: Option<TimestampMs>,
    pub last_error: Option<String>,
    pub items_last: usize,
    pub new_last: usize,
    pub rejected_last: usize,
    pub items_total: u64,
    pub latency_ms: Option<u64>,
    pub next_due_ms: TimestampMs,
    pub failures: u32,
    pub key_env: String,
}

/// Market reaction to one news cluster, measured on archived ticks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reaction {
    pub cluster_id: String,
    pub title: String,
    pub category: String,
    pub symbol: String,
    pub published_ms: TimestampMs,
    pub ticks_before: usize,
    pub ticks_after: usize,
    /// Mid move in points at each horizon (seconds) after publication; None = no tick yet.
    pub moves: Vec<(i64, Option<f64>)>,
    pub max_up_points: f64,
    pub max_down_points: f64,
    /// Mean spread in the 15 min after / in the 5 min before.
    pub spread_ratio: Option<f64>,
    /// Tick rate in the 5 min after / in the 5 min before.
    pub activity_ratio: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReactionSummary {
    pub category: String,
    pub symbol: String,
    pub events: usize,
    pub mean_abs_move_60s: Option<f64>,
    pub mean_abs_move_300s: Option<f64>,
    pub mean_spread_ratio: Option<f64>,
    pub mean_activity_ratio: Option<f64>,
}

#[derive(Default)]
pub(crate) struct NewsIntel {
    pub store: NewsStore,
    pub statuses: BTreeMap<String, ConnectorStatus>,
    pub in_flight: HashSet<String>,
    pub calendar: Vec<CalendarEntry>,
    pub shocks: BTreeMap<String, Shock>,
    pub shock_history: VecDeque<Shock>,
    pub reactions: Vec<Reaction>,
    pub studied: HashSet<String>,
    pub reaction_in_flight: bool,
    pub last_reaction_run_ms: TimestampMs,
    pub last_shock_check_ms: TimestampMs,
    pub last_prune_ms: TimestampMs,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NewsIntelView {
    pub enabled: bool,
    pub connectors: Vec<ConnectorStatus>,
    /// No source answered for an hour: the news shown are no longer current.
    pub outdated: bool,
    pub items: Vec<intel::NewsItem>,
    pub clusters: Vec<intel::Cluster>,
    pub calendar: Vec<CalendarEntry>,
    pub shocks: Vec<Shock>,
    pub shock_history: Vec<Shock>,
    pub reactions: Vec<Reaction>,
    pub reaction_summary: Vec<ReactionSummary>,
    pub by_category: BTreeMap<String, usize>,
    pub by_currency: BTreeMap<String, usize>,
    pub disclaimer: String,
}

const REACTION_HORIZONS: [i64; 6] = [1, 5, 30, 60, 300, 900];

impl Engine {
    pub(crate) async fn load_news_intel(&mut self) {
        let now = now_ms();
        for c in &self.cfg.news_intel.connectors {
            self.news_intel.statuses.insert(
                c.id.clone(),
                ConnectorStatus {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    kind: format!("{:?}", c.kind),
                    tier: c.tier.label().into(),
                    enabled: c.enabled && self.cfg.news_intel.enabled,
                    state: if c.enabled && self.cfg.news_intel.enabled { "pending".into() } else { "disabled".into() },
                    key_env: c.key_env.clone(),
                    next_due_ms: now + first_delay_ms(c),
                    ..Default::default()
                },
            );
        }
        let since = now - self.cfg.news_intel.keep_hours * 3_600_000;
        if let Ok(rows) = self.store.news_items_since(since, 5_000).await {
            let mut items: Vec<intel::NewsItem> = rows.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
            items.sort_by_key(|i| i.published_ms);
            let n = items.len();
            for i in items {
                self.news_intel.store.insert(i);
            }
            if n > 0 {
                self.log("info", "news", format!("{n} actualités des {} dernières heures rechargées", self.cfg.news_intel.keep_hours));
            }
        }
        if let Ok(Some(r)) = self.store.kv_get::<Vec<Reaction>>("news_reactions").await {
            self.news_intel.studied = r.iter().map(|x| format!("{}|{}", x.cluster_id, x.symbol)).collect();
            self.news_intel.reactions = r;
        }
    }

    pub(crate) fn news_intel_tick(&mut self, now: TimestampMs) {
        if !self.cfg.news_intel.enabled {
            return;
        }
        let due: Vec<ConnectorConfig> = self
            .cfg
            .news_intel
            .connectors
            .iter()
            .filter(|c| c.enabled && !self.news_intel.in_flight.contains(&c.id))
            .filter(|c| self.news_intel.statuses.get(&c.id).is_some_and(|s| now >= s.next_due_ms))
            .cloned()
            .collect();
        for c in due.into_iter().take(4usize.saturating_sub(self.news_intel.in_flight.len())) {
            self.news_intel.in_flight.insert(c.id.clone());
            if let Some(s) = self.news_intel.statuses.get_mut(&c.id) {
                s.last_attempt_ms = Some(now);
            }
            let tx = self.internal_tx.clone();
            tokio::task::spawn_blocking(move || {
                let r = intel::fetch_connector(&c);
                let _ = tx.blocking_send(Internal::NewsIntelFetched { id: c.id.clone(), result: r });
            });
        }
        // shocks: once per second, per instrument, with the market's own reaction
        if now - self.news_intel.last_shock_check_ms >= 1_000 {
            self.news_intel.last_shock_check_ms = now;
            self.check_shocks(now);
        }
        if now - self.news_intel.last_prune_ms >= 600_000 {
            self.news_intel.last_prune_ms = now;
            let keep = self.cfg.news_intel.keep_hours * 3_600_000;
            self.news_intel.store.prune(now, keep);
        }
        if self.cfg.news_intel.study_reactions && !self.news_intel.reaction_in_flight && now - self.news_intel.last_reaction_run_ms >= 15 * 60_000 {
            self.news_intel.last_reaction_run_ms = now;
            self.start_reaction_study(now);
        }
    }

    pub(crate) async fn on_news_intel_fetched(&mut self, id: String, result: Result<FetchOutcome, FetchError>) {
        self.news_intel.in_flight.remove(&id);
        let now = now_ms();
        let Some(c) = self.cfg.news_intel.connectors.iter().find(|c| c.id == id).cloned() else { return };
        let refresh = c.refresh_minutes as i64 * 60_000;
        match result {
            Ok(out) => {
                let mut new_items = Vec::new();
                let mut rejected = 0;
                for a in &out.articles {
                    match intel::analyse(a, &c, now) {
                        Ok(item) => {
                            if self.news_intel.store.insert(item.clone()) {
                                // the stored cluster id is set by the insertion
                                let stored = self.news_intel.store.items.get(&item.id).cloned().unwrap_or(item);
                                new_items.push(stored);
                            }
                        }
                        Err(_) => rejected += 1,
                    }
                }
                for i in &new_items {
                    let payload = serde_json::to_value(i).unwrap_or_default();
                    let cat = serde_json::to_value(i.category).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
                    if let Err(e) = self.store.upsert_news_item(&i.id, &i.cluster_id, i.published_ms, i.collected_ms, &i.source_id, &cat, i.importance, &payload).await {
                        self.log("warn", "news", format!("actualité non enregistrée: {e}"));
                        break;
                    }
                }
                if !out.calendar.is_empty() {
                    let mut cal = out.calendar.clone();
                    cal.sort_by_key(|e| e.ts_ms);
                    self.news_intel.calendar = cal;
                }
                let important: Vec<String> = new_items.iter().filter(|i| i.importance >= 0.8 && now - i.published_ms < 3_600_000).map(|i| format!("{} ({})", i.title, i.source_name)).collect();
                if let Some(s) = self.news_intel.statuses.get_mut(&id) {
                    s.state = "ok".into();
                    s.last_ok_ms = Some(now);
                    s.last_error = None;
                    s.items_last = out.articles.len() + out.calendar.len();
                    s.new_last = new_items.len();
                    s.rejected_last = rejected;
                    s.items_total += new_items.len() as u64;
                    s.latency_ms = Some(out.latency_ms);
                    s.failures = 0;
                    s.next_due_ms = now + refresh;
                }
                for t in important.into_iter().take(3) {
                    self.log("warn", "news", format!("information importante: {t}"));
                }
            }
            Err(e) => {
                let label = e.label();
                let (state, delay) = match &e {
                    FetchError::ConfigurationRequired(_) => ("configuration_required", 6 * 3_600_000),
                    FetchError::RateLimited(_) => ("rate_limited", -1),
                    FetchError::Refused(_) => ("refused", 6 * 3_600_000),
                    _ => ("error", 0),
                };
                let first = self.news_intel.statuses.get(&id).map(|s| s.last_error.as_deref() != Some(label.as_str())).unwrap_or(true);
                if let Some(s) = self.news_intel.statuses.get_mut(&id) {
                    s.failures += 1;
                    let backoff = match delay {
                        d if d > 0 => d,
                        // Rate limited: wait longer after each refusal (2, 4, 8, 16 x the period).
                        d if d < 0 => (refresh * 2i64.pow(s.failures.min(4))).min(6 * 3_600_000),
                        _ => (refresh * 2i64.pow(s.failures.min(5))).min(6 * 3_600_000),
                    };
                    s.state = state.into();
                    s.last_error = Some(label.clone());
                    s.next_due_ms = now + backoff;
                }
                if first && state == "rate_limited" {
                    // Not a fault of AEGIS nor of the source: said once, without a warning.
                    let wait = self.news_intel.statuses.get(&id).map(|s| (s.next_due_ms - now) / 60_000).unwrap_or(0);
                    self.log("info", "news", format!("source {}: {label} — nouvel essai dans {wait} min (messages suivants omis)", c.name));
                } else if first && state != "configuration_required" {
                    self.log("warn", "news", format!("source {}: {label}", c.name));
                }
            }
        }
        self.cache.dirty = true;
    }

    fn check_shocks(&mut self, now: TimestampMs) {
        let symbols: Vec<String> = self.specs.keys().cloned().collect();
        self.news_intel.shocks.retain(|_, s| s.until_ms > now);
        for sym in symbols {
            if self.news_intel.shocks.contains_key(&sym) {
                continue;
            }
            let market = self.tick.symbols.get(&sym).and_then(|t| t.features.as_ref()).map(|f| (f.spread_z, f.burst));
            let exposure = intel::instrument_exposure(&sym);
            if exposure.is_empty() {
                continue;
            }
            if let Some(s) = intel::detect_shock(&self.news_intel.store, &exposure, market, now, &self.cfg.news_intel.shock) {
                let fresh = !self.news_intel.shock_history.iter().any(|h| h.cluster_ids == s.cluster_ids && h.currencies == s.currencies && now - h.ts_ms < 3_600_000);
                if fresh {
                    self.alert("warning", "news", format!("CHOC D'ACTUALITÉ sur {sym}: {} — nouvelles entrées suspendues {} min", s.reasons.join(" ; "), self.cfg.news_intel.shock.suspend_min));
                    self.news_intel.shock_history.push_front(s.clone());
                    self.news_intel.shock_history.truncate(100);
                    self.news_intel.shocks.insert(sym, s);
                }
            }
        }
    }

    /// Active news shock on an instrument (entries are suspended while it lasts).
    pub(crate) fn news_shock(&self, symbol: &str, now: TimestampMs) -> Option<&Shock> {
        self.news_intel.shocks.get(symbol).filter(|s| s.until_ms > now)
    }

    fn start_reaction_study(&mut self, now: TimestampMs) {
        let Some(lab) = &self.tick.lab else { return };
        let root = lab.root.clone();
        let min_imp = self.cfg.news_intel.reaction_min_importance;
        let symbols: Vec<(String, f64)> = self.specs.values().map(|s| (s.symbol.clone(), s.point)).collect();
        let mut jobs = Vec::new();
        for c in self.news_intel.store.clusters.values() {
            // only events whose 15-minute window is over, from the last 3 days
            if c.importance < min_imp || now - c.first_published_ms < 16 * 60_000 || now - c.first_published_ms > 72 * 3_600_000 {
                continue;
            }
            for (sym, point) in &symbols {
                let exp = intel::instrument_exposure(sym);
                if !c.currencies.iter().any(|x| exp.contains(x)) {
                    continue;
                }
                let key = format!("{}|{}", c.id, sym);
                if self.news_intel.studied.contains(&key) {
                    continue;
                }
                jobs.push((c.clone(), sym.clone(), *point));
            }
        }
        if jobs.is_empty() {
            return;
        }
        self.news_intel.reaction_in_flight = true;
        let tx = self.internal_tx.clone();
        tokio::task::spawn_blocking(move || {
            let lab = aegis_ticklab::TickLab::open(&root);
            let mut out = Vec::new();
            let mut done = Vec::new();
            if let Ok(lab) = lab {
                for (c, sym, point) in jobs.into_iter().take(200) {
                    done.push(format!("{}|{}", c.id, sym));
                    let t0 = c.first_published_ms;
                    let Ok(ticks) = lab.read_range(&sym, t0 - 5 * 60_000, t0 + 15 * 60_000) else { continue };
                    if let Some(r) = measure_reaction(&c, &sym, point, &ticks) {
                        out.push(r);
                    }
                }
            }
            let _ = tx.blocking_send(Internal::NewsReactions { reactions: out, studied: done });
        });
    }

    pub(crate) async fn on_news_reactions(&mut self, reactions: Vec<Reaction>, studied: Vec<String>) {
        self.news_intel.reaction_in_flight = false;
        let n = reactions.len();
        self.news_intel.studied.extend(studied);
        self.news_intel.reactions.extend(reactions);
        self.news_intel.reactions.sort_by_key(|r| std::cmp::Reverse(r.published_ms));
        self.news_intel.reactions.truncate(2_000);
        if n > 0 {
            self.log("info", "news", format!("réaction du marché mesurée sur {n} événement(s) (ticks archivés)"));
            let _ = self.store.kv_set("news_reactions", &self.news_intel.reactions).await;
        }
    }

    pub(crate) fn news_intel_view(&self, now: TimestampMs) -> NewsIntelView {
        let mut items: Vec<intel::NewsItem> = self.news_intel.store.items.values().cloned().collect();
        items.sort_by_key(|i| std::cmp::Reverse(i.published_ms));
        items.truncate(300);
        let mut clusters: Vec<intel::Cluster> = self.news_intel.store.clusters.values().cloned().collect();
        clusters.sort_by_key(|c| std::cmp::Reverse(c.last_update_ms));
        clusters.truncate(200);
        let mut by_category = BTreeMap::new();
        let mut by_currency = BTreeMap::new();
        for c in self.news_intel.store.clusters.values().filter(|c| now - c.first_published_ms < 24 * 3_600_000) {
            *by_category.entry(serde_json::to_value(c.category).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()).or_insert(0) += 1;
            for cur in &c.currencies {
                *by_currency.entry(cur.clone()).or_insert(0) += 1;
            }
        }
        let connectors: Vec<ConnectorStatus> = self
            .news_intel
            .statuses
            .values()
            .map(|s| {
                let mut s = s.clone();
                let refresh = self.cfg.news_intel.connectors.iter().find(|c| c.id == s.id).map(|c| c.refresh_minutes as i64 * 60_000).unwrap_or(900_000);
                if s.state == "ok" && s.last_ok_ms.is_some_and(|t| now - t > 3 * refresh) {
                    s.state = "stale".into();
                }
                s
            })
            .collect();
        let any_recent = connectors.iter().any(|s| s.last_ok_ms.is_some_and(|t| now - t < 3_600_000));
        // aggregate reactions by category and symbol
        let mut agg: BTreeMap<(String, String), Vec<&Reaction>> = BTreeMap::new();
        for r in &self.news_intel.reactions {
            agg.entry((r.category.clone(), r.symbol.clone())).or_default().push(r);
        }
        let mean = |v: Vec<f64>| if v.is_empty() { None } else { Some(v.iter().sum::<f64>() / v.len() as f64) };
        let reaction_summary = agg
            .into_iter()
            .map(|((cat, sym), rs)| ReactionSummary {
                category: cat,
                symbol: sym,
                events: rs.len(),
                mean_abs_move_60s: mean(rs.iter().filter_map(|r| r.moves.iter().find(|m| m.0 == 60).and_then(|m| m.1)).map(f64::abs).collect()),
                mean_abs_move_300s: mean(rs.iter().filter_map(|r| r.moves.iter().find(|m| m.0 == 300).and_then(|m| m.1)).map(f64::abs).collect()),
                mean_spread_ratio: mean(rs.iter().filter_map(|r| r.spread_ratio).collect()),
                mean_activity_ratio: mean(rs.iter().filter_map(|r| r.activity_ratio).collect()),
            })
            .collect();
        NewsIntelView {
            enabled: self.cfg.news_intel.enabled,
            outdated: self.cfg.news_intel.enabled && !any_recent && now - self.started_ms > 600_000,
            connectors,
            items,
            clusters,
            calendar: self.news_intel.calendar.iter().filter(|e| e.ts_ms >= now - 12 * 3_600_000).take(200).cloned().collect(),
            shocks: self.news_intel.shocks.values().filter(|s| s.until_ms > now).cloned().collect(),
            shock_history: self.news_intel.shock_history.iter().take(50).cloned().collect(),
            reactions: self.news_intel.reactions.iter().take(100).cloned().collect(),
            reaction_summary,
            by_category,
            by_currency,
            disclaimer: "Les réactions mesurées sont des associations observées sur les ticks archivés, pas des relations de cause à effet; la tonalité d'un texte n'indique pas la direction d'un prix.".into(),
        }
    }

    pub(crate) fn cmd_news_refresh(&mut self) -> crate::command::Reply {
        if !self.cfg.news_intel.enabled {
            return Err("News Intelligence désactivée dans la configuration".into());
        }
        let now = now_ms();
        let mut n = 0;
        for s in self.news_intel.statuses.values_mut().filter(|s| s.enabled && s.state != "configuration_required") {
            // never faster than the source's own limit
            let min_gap = self.cfg.news_intel.connectors.iter().find(|c| c.id == s.id).map(|c| c.refresh_minutes as i64 * 60_000 / 3).unwrap_or(300_000);
            if s.last_attempt_ms.is_none_or(|t| now - t >= min_gap) {
                s.next_due_ms = now;
                n += 1;
            }
        }
        let _ = json!({});
        Ok(format!("{n} source(s) interrogée(s) maintenant (les autres respectent leur limite de fréquence)"))
    }
}

/// Mid-price reaction around a publication, from the archived ticks.
pub(crate) fn measure_reaction(c: &intel::Cluster, symbol: &str, point: f64, ticks: &[RichTick]) -> Option<Reaction> {
    let t0 = c.first_published_ms;
    let p = if point > 0.0 { point } else { 1e-5 };
    let before: Vec<&RichTick> = ticks.iter().filter(|t| t.ts_ms < t0 && t.ts_ms >= t0 - 5 * 60_000).collect();
    let after: Vec<&RichTick> = ticks.iter().filter(|t| t.ts_ms >= t0 && t.ts_ms <= t0 + 15 * 60_000).collect();
    let ref_mid = before.last().map(|t| t.mid())?;
    if after.is_empty() {
        return None;
    }
    let at = |s: i64| ticks.iter().rev().find(|t| t.ts_ms <= t0 + s * 1_000 && t.ts_ms >= t0).map(|t| (t.mid() - ref_mid) / p);
    let moves = REACTION_HORIZONS.iter().map(|h| (*h, if after.last().is_some_and(|l| l.ts_ms >= t0 + h * 1_000) || at(*h).is_some() { at(*h) } else { None })).collect();
    let max_up = after.iter().map(|t| (t.mid() - ref_mid) / p).fold(0.0, f64::max);
    let max_down = after.iter().map(|t| (t.mid() - ref_mid) / p).fold(0.0, f64::min);
    let mean_spread = |v: &[&RichTick]| if v.is_empty() { None } else { Some(v.iter().map(|t| t.spread()).sum::<f64>() / v.len() as f64) };
    let spread_ratio = match (mean_spread(&before), mean_spread(&after)) {
        (Some(b), Some(a)) if b > 0.0 => Some(a / b),
        _ => None,
    };
    let after5 = after.iter().filter(|t| t.ts_ms <= t0 + 5 * 60_000).count();
    let activity_ratio = if before.is_empty() { None } else { Some(after5 as f64 / before.len() as f64) };
    Some(Reaction {
        cluster_id: c.id.clone(),
        title: c.title.clone(),
        category: serde_json::to_value(c.category).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(),
        symbol: symbol.into(),
        published_ms: t0,
        ticks_before: before.len(),
        ticks_after: after.len(),
        moves,
        max_up_points: max_up,
        max_down_points: max_down,
        spread_ratio,
        activity_ratio,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reaction_is_measured_from_the_last_tick_before_publication() {
        let t0 = 1_000_000_000;
        let c = intel::Cluster {
            id: "c".into(),
            title: "Fed cuts".into(),
            first_published_ms: t0,
            first_source: "Fed".into(),
            last_update_ms: t0,
            sources: vec![],
            items: vec![],
            category: intel::Category::MonetaryPolicy,
            currencies: vec!["USD".into()],
            importance: 1.0,
            official: true,
            tone: 0.0,
            verification: "verified".into(),
            contradictory: false,
        };
        let mut ticks = Vec::new();
        for i in 0..300 {
            ticks.push(RichTick::basic(t0 - 300_000 + i * 1_000, 1.10000, 1.10002)); // flat before, 1 tick/s
        }
        for i in 0..900 {
            let up = (i as f64).min(100.0) * 0.00001; // +100 points over 100 s, wider spread
            ticks.push(RichTick::basic(t0 + i * 500, 1.10000 + up, 1.10006 + up));
        }
        let r = measure_reaction(&c, "EURUSD", 0.00001, &ticks).unwrap();
        let m = |h: i64| r.moves.iter().find(|x| x.0 == h).unwrap().1.unwrap();
        assert!((m(1) - 4.0).abs() < 0.6, "{}", m(1)); // 2 ticks after + spread widening of 2 pts on the mid
        assert!((m(60) - 102.0).abs() < 1.5, "{}", m(60));
        assert!(r.max_up_points >= 100.0 && r.max_down_points == 0.0);
        assert!(r.spread_ratio.unwrap() > 2.5 && r.activity_ratio.unwrap() > 1.5);
        // no tick before publication: nothing is claimed
        assert!(measure_reaction(&c, "EURUSD", 0.00001, &ticks[300..]).is_none());
    }
}

/// Delay before a connector's first request after the engine starts. GDELT refuses (HTTP 429)
/// an address that queried it a few seconds earlier: a restart, or another AEGIS engine on the
/// same machine (seen during the 2026-12-03 demo test), got a 429 on the very first request.
fn first_delay_ms(c: &ConnectorConfig) -> i64 {
    match c.kind {
        aegis_news::intel::ConnectorKind::Gdelt => 60_000,
        _ => 0,
    }
}
