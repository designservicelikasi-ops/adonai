//! User strategies as DATA: conditional rules on named measures.
//!
//! A [`RuleSpec`] is a list of conditions (`measure op value`, optionally held over N
//! consecutive observations) for BUY and/or SELL, plus indicator periods and exits. It is
//! validated, evaluated by [`RuleStrategy`] and never executed as code: a user strategy can
//! only read the measures of the catalogue and propose a side. Costs, risk limits, the
//! Risk Guardian and the emergency stop apply to it exactly as to the built-in strategies.

use crate::features::TickFeatures;
use crate::fusion::MarketContext;
use crate::indic;
use crate::named::Confirm;
use crate::strategies::{Exits, TickSignal, TickStrategy};
use aegis_types::Side;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;

pub const MAX_CONDITIONS: usize = 24;

pub fn is_custom_id(id: &str) -> bool {
    id.starts_with("custom_")
}

/// A valid custom id: `custom_` + 1..48 of [a-z0-9_].
pub fn valid_custom_id(id: &str) -> bool {
    let rest = id.strip_prefix("custom_").unwrap_or("");
    !rest.is_empty() && rest.len() <= 48 && rest.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// How a measure is mirrored when a SELL rule is derived from a BUY rule.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mirror {
    /// Same condition for both sides (spread, frequency, volatility…).
    Same,
    /// Value negated (velocity, momentum, imbalance…).
    Negate,
    /// Value reflected around a centre (RSI around 50, range position around 0.5).
    Around(f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasureInfo {
    pub id: String,
    pub label: String,
    pub unit: String,
    /// "ticks", "bougies" or "contexte".
    pub source: String,
    pub mirror: Mirror,
    pub description: String,
}

const WINDOWS: [(&str, i64); 3] = [("500ms", 500), ("2s", 2_000), ("10s", 10_000)];

/// Every measure a rule may use.
pub fn catalog() -> Vec<MeasureInfo> {
    let mut v = Vec::new();
    let m = |id: String, label: String, unit: &str, source: &str, mirror: Mirror, d: &str| MeasureInfo { id, label, unit: unit.into(), source: source.into(), mirror, description: d.into() };
    for (w, _) in WINDOWS {
        v.push(m(format!("velocity_{w}"), format!("Vitesse des ticks {w}"), "pts/s", "ticks", Mirror::Negate, "variation du prix moyen par seconde sur la fenêtre"));
        v.push(m(format!("acceleration_{w}"), format!("Accélération {w}"), "pts/s²", "ticks", Mirror::Negate, "variation de vitesse entre les deux moitiés de la fenêtre"));
        v.push(m(format!("momentum_{w}"), format!("Momentum normalisé {w}"), "", "ticks", Mirror::Negate, "déplacement / (volatilité tick × √mouvements)"));
        v.push(m(format!("imbalance_{w}"), format!("Déséquilibre des ticks {w}"), "-1..1", "ticks", Mirror::Negate, "(ticks montants − descendants) / mouvements : compte de variations de prix, PAS un volume acheteur/vendeur"));
        v.push(m(format!("micro_volatility_{w}"), format!("Micro-volatilité {w}"), "pts", "ticks", Mirror::Same, "écart-type des variations tick à tick"));
        v.push(m(format!("oscillation_{w}"), format!("Oscillation (bruit) {w}"), "0..1", "ticks", Mirror::Same, "part des changements de direction"));
        v.push(m(format!("persistence_{w}"), format!("Persistance directionnelle {w}"), "0..1", "ticks", Mirror::Same, "plus longue série dans un sens / mouvements"));
        v.push(m(format!("frequency_{w}"), format!("Fréquence des ticks {w}"), "ticks/s", "ticks", Mirror::Same, "nombre de ticks par seconde"));
        v.push(m(format!("range_{w}"), format!("Amplitude {w}"), "pts", "ticks", Mirror::Same, "plus haut − plus bas du prix moyen"));
        v.push(m(format!("range_position_{w}"), format!("Position dans l'amplitude {w}"), "0..1", "ticks", Mirror::Around(0.5), "0 = au plus bas, 1 = au plus haut"));
        v.push(m(format!("displacement_{w}"), format!("Déplacement {w}"), "pts", "ticks", Mirror::Negate, "dernier prix − premier prix de la fenêtre"));
        v.push(m(format!("breakout_{w}"), format!("Cassure {w}"), "-1/0/1", "ticks", Mirror::Negate, "+1 au-dessus du plus haut antérieur, −1 sous le plus bas"));
        v.push(m(format!("reversal_{w}"), format!("Retournement {w}"), "-1/0/1", "ticks", Mirror::Negate, "+1 retournement à la hausse, −1 à la baisse"));
    }
    v.push(m("spread_points".into(), "Spread".into(), "pts", "ticks", Mirror::Same, "spread du dernier tick"));
    v.push(m("spread_z".into(), "Variation du spread (z)".into(), "σ", "ticks", Mirror::Same, "écart du spread à sa moyenne récente, en écarts-types"));
    v.push(m("burst".into(), "Rafale (mouvement brusque)".into(), "ratio", "ticks", Mirror::Same, "fréquence 1 s / fréquence longue"));
    v.push(m("speed_change".into(), "Changement de rythme".into(), "ratio", "ticks", Mirror::Same, "fréquence 1 s / fréquence 5 s − 1 (négatif = ralentissement)"));
    v.push(m("ema_gap_atr".into(), "Écart EMA rapide − lente".into(), "ATR", "bougies", Mirror::Negate, "(EMA rapide − EMA lente) / ATR14 sur les bougies clôturées"));
    v.push(m("rsi".into(), "RSI".into(), "0..100", "bougies", Mirror::Around(50.0), "RSI de Wilder sur les bougies clôturées"));
    v.push(m("candle_momentum_atr".into(), "Momentum des bougies".into(), "ATR", "bougies", Mirror::Negate, "(clôture − clôture N bougies avant) / ATR14"));
    v.push(m("atr_points".into(), "ATR14".into(), "pts", "bougies", Mirror::Same, "volatilité des bougies en points"));
    v.push(m("candle_range_position".into(), "Position dans le range des bougies".into(), "0..1", "bougies", Mirror::Around(0.5), "0 = bas du range de N bougies, 1 = haut"));
    v.push(m("mtf_bias".into(), "Contexte multi-unités".into(), "-1..1", "contexte", Mirror::Negate, "accord M1..H1 : +1 haussier, −1 baissier"));
    v.push(m("news_blocked".into(), "Actualité bloquante".into(), "0/1", "contexte", Mirror::Same, "1 quand News Intelligence suspend les entrées"));
    v.push(m("minutes_since_news".into(), "Minutes depuis une annonce majeure".into(), "min", "contexte", Mirror::Same, "temps écoulé depuis la dernière annonce à fort impact (absent = inconnu)"));
    v
}

pub fn measure_info(id: &str) -> Option<MeasureInfo> {
    catalog().into_iter().find(|m| m.id == id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Gt,
    Ge,
    Lt,
    Le,
    /// value ≤ x ≤ value2
    Between,
    /// |x| > value
    AbsGt,
    /// |x| < value
    AbsLt,
}

impl Op {
    pub fn symbol(self) -> &'static str {
        match self {
            Op::Gt => ">",
            Op::Ge => "≥",
            Op::Lt => "<",
            Op::Le => "≤",
            Op::Between => "entre",
            Op::AbsGt => "|x| >",
            Op::AbsLt => "|x| <",
        }
    }
    fn test(self, x: f64, a: f64, b: f64) -> bool {
        match self {
            Op::Gt => x > a,
            Op::Ge => x >= a,
            Op::Lt => x < a,
            Op::Le => x <= a,
            Op::Between => x >= a && x <= b,
            Op::AbsGt => x.abs() > a,
            Op::AbsLt => x.abs() < a,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub measure: String,
    pub op: Op,
    pub value: f64,
    /// Upper bound for `between`.
    #[serde(default)]
    pub value2: f64,
    /// Must hold over this many consecutive observations (0 or 1 = immediately).
    #[serde(default)]
    pub persist: u32,
}

impl Condition {
    pub fn describe(&self) -> String {
        let label = measure_info(&self.measure).map(|m| m.label).unwrap_or_else(|| self.measure.clone());
        let base = match self.op {
            Op::Between => format!("{label} entre {} et {}", fmt(self.value), fmt(self.value2)),
            Op::AbsGt | Op::AbsLt => format!("|{label}| {} {}", if self.op == Op::AbsGt { ">" } else { "<" }, fmt(self.value)),
            op => format!("{label} {} {}", op.symbol(), fmt(self.value)),
        };
        if self.persist > 1 {
            format!("{base} pendant {} observations", self.persist)
        } else {
            base
        }
    }

    /// The same condition for the other side.
    pub fn mirrored(&self) -> Condition {
        let mirror = measure_info(&self.measure).map(|m| m.mirror).unwrap_or(Mirror::Same);
        let flip = |op: Op| match op {
            Op::Gt => Op::Lt,
            Op::Ge => Op::Le,
            Op::Lt => Op::Gt,
            Op::Le => Op::Ge,
            o => o,
        };
        match (mirror, self.op) {
            (Mirror::Same, _) | (_, Op::AbsGt) | (_, Op::AbsLt) => self.clone(),
            (Mirror::Negate, Op::Between) => Condition { value: -self.value2, value2: -self.value, ..self.clone() },
            (Mirror::Around(c), Op::Between) => Condition { value: 2.0 * c - self.value2, value2: 2.0 * c - self.value, ..self.clone() },
            (Mirror::Negate, op) => Condition { op: flip(op), value: -self.value, ..self.clone() },
            (Mirror::Around(c), op) => Condition { op: flip(op), value: 2.0 * c - self.value, ..self.clone() },
        }
    }
}

fn fmt(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".into()
    } else {
        s.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// Every condition must hold.
    #[default]
    All,
    /// At least one condition must hold.
    Any,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct RuleSet {
    pub combine: Combine,
    pub conditions: Vec<Condition>,
}

/// Periods of the candle indicators the rules may read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IndicatorParams {
    pub ema_fast: usize,
    pub ema_slow: usize,
    pub rsi_period: usize,
    pub momentum_bars: usize,
    pub range_bars: usize,
}

impl Default for IndicatorParams {
    fn default() -> Self {
        IndicatorParams { ema_fast: 8, ema_slow: 21, rsi_period: 14, momentum_bars: 5, range_bars: 30 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuleSpec {
    pub name: String,
    pub description: String,
    pub buy: Option<RuleSet>,
    pub sell: Option<RuleSet>,
    /// Derive the SELL rules from the BUY rules (signed measures mirrored).
    pub mirror_sell: bool,
    /// Two observations further apart than this do not count as consecutive (ms).
    pub persist_max_gap_ms: i64,
    pub indicators: IndicatorParams,
    pub exits: Exits,
}

impl Default for RuleSpec {
    fn default() -> Self {
        RuleSpec {
            name: "Nouvelle stratégie".into(),
            description: String::new(),
            buy: None,
            sell: None,
            mirror_sell: false,
            persist_max_gap_ms: 5_000,
            indicators: IndicatorParams::default(),
            exits: Exits::default(),
        }
    }
}

impl RuleSpec {
    /// Technical validation: refused when it cannot run as written.
    pub fn validate(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err("nom obligatoire (80 caractères au plus)".into());
        }
        if self.description.chars().count() > 2_000 {
            return Err("description trop longue (2 000 caractères au plus)".into());
        }
        let buy = self.buy.as_ref().map(|r| r.conditions.len()).unwrap_or(0);
        let sell = self.sell.as_ref().map(|r| r.conditions.len()).unwrap_or(0);
        if buy == 0 && sell == 0 {
            return Err("au moins une condition d'achat ou de vente est nécessaire".into());
        }
        if self.mirror_sell && (buy == 0 || sell > 0) {
            return Err("le miroir de vente se déduit des conditions d'achat : conditions d'achat requises, aucune condition de vente".into());
        }
        for (side, set) in [("achat", &self.buy), ("vente", &self.sell)] {
            let Some(set) = set else { continue };
            if set.conditions.len() > MAX_CONDITIONS {
                return Err(format!("{side}: {MAX_CONDITIONS} conditions au plus"));
            }
            for c in &set.conditions {
                if measure_info(&c.measure).is_none() {
                    return Err(format!("{side}: mesure inconnue « {} »", c.measure));
                }
                if !c.value.is_finite() || !c.value2.is_finite() {
                    return Err(format!("{side}: valeur non numérique pour {}", c.measure));
                }
                if c.op == Op::Between && c.value > c.value2 {
                    return Err(format!("{side}: {} entre {} et {} (bornes inversées)", c.measure, c.value, c.value2));
                }
                if c.persist > 100 {
                    return Err(format!("{side}: persistance de {} observations (100 au plus)", c.persist));
                }
            }
        }
        let i = &self.indicators;
        if i.ema_fast < 2 || i.ema_slow <= i.ema_fast || i.ema_slow > 400 || !(2..=200).contains(&i.rsi_period) || !(1..=200).contains(&i.momentum_bars) || !(5..=400).contains(&i.range_bars) {
            return Err("indicateurs: EMA rapide ≥ 2 < lente ≤ 400, RSI 2..200, momentum 1..200, range 5..400".into());
        }
        if !(100..=600_000).contains(&self.persist_max_gap_ms) {
            return Err("écart maximal entre observations: 100 ms..10 min".into());
        }
        self.exits.validate()?;
        let errors: Vec<String> = self.lint().into_iter().filter(|l| l.starts_with("ERREUR")).collect();
        if !errors.is_empty() {
            return Err(errors.join(" ; "));
        }
        Ok(())
    }

    /// Logic check: "ERREUR…" makes a side impossible, "ATTENTION…" is a warning.
    pub fn lint(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (side, set) in [("achat", self.buy.as_ref()), ("vente", self.sell.as_ref())] {
            let Some(set) = set else { continue };
            if set.combine == Combine::All {
                // Contradictory bounds on one measure.
                let mut bounds: HashMap<&str, (f64, f64)> = HashMap::new();
                for c in &set.conditions {
                    let b = bounds.entry(c.measure.as_str()).or_insert((f64::NEG_INFINITY, f64::INFINITY));
                    match c.op {
                        Op::Gt | Op::Ge => b.0 = b.0.max(c.value),
                        Op::Lt | Op::Le => b.1 = b.1.min(c.value),
                        Op::Between => {
                            b.0 = b.0.max(c.value);
                            b.1 = b.1.min(c.value2);
                        }
                        _ => {}
                    }
                }
                for (m, (lo, hi)) in bounds {
                    if lo > hi || (lo == hi && set.conditions.iter().any(|c| c.measure == m && matches!(c.op, Op::Gt | Op::Lt))) {
                        out.push(format!("ERREUR {side}: conditions contradictoires sur {m} (jamais vraies ensemble)"));
                    }
                }
            }
            if !set.conditions.iter().any(|c| c.measure.starts_with("spread")) {
                out.push(format!("ATTENTION {side}: aucune condition de spread (le spread maximal des sorties, {} pts, reste appliqué)", self.exits.max_spread_points));
            }
        }
        if self.exits.no_individual_stop {
            out.push("ATTENTION RISQUE ÉLEVÉ: aucun stop-loss individuel. Le stop d'urgence du Risk Guardian reste posé chez le broker; les limites et l'arrêt d'urgence restent actifs.".into());
        }
        if self.buy.is_some() && self.sell.is_some() && !self.mirror_sell {
            let b = self.buy.as_ref().map(|s| s.conditions.iter().map(|c| c.describe()).collect::<Vec<_>>()).unwrap_or_default();
            let s = self.sell.as_ref().map(|s| s.conditions.iter().map(|c| c.describe()).collect::<Vec<_>>()).unwrap_or_default();
            if !b.is_empty() && b == s {
                out.push("ERREUR: conditions d'achat et de vente identiques (les deux côtés se déclencheraient ensemble)".into());
            }
        }
        out
    }

    /// The SELL rules actually used (explicit or mirrored).
    pub fn effective_sell(&self) -> Option<RuleSet> {
        if self.mirror_sell {
            self.buy.as_ref().map(|b| RuleSet { combine: b.combine, conditions: b.conditions.iter().map(|c| c.mirrored()).collect() })
        } else {
            self.sell.clone()
        }
    }

    /// Human-readable rules, as presented before saving.
    pub fn describe(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (side, set) in [("ACHETER", self.buy.clone()), ("VENDRE", self.effective_sell())] {
            if let Some(set) = set {
                let join = if set.combine == Combine::All { " ET " } else { " OU " };
                out.push(format!("{side} lorsque {}", set.conditions.iter().map(|c| c.describe()).collect::<Vec<_>>().join(join)));
            }
        }
        let e = &self.exits;
        out.push(format!(
            "Sorties : cible ≥ {} pts (× {} micro-volatilité, ≥ {} × spread), {}, spread maximal {} pts",
            fmt(e.tp_min_points),
            fmt(e.tp_vol_mult),
            fmt(e.tp_spread_mult),
            if e.no_individual_stop { "SANS stop-loss individuel (risque élevé ; stop d'urgence du Risk Guardian conservé)".to_string() } else { format!("stop = {} × cible (≥ {} pts)", fmt(e.sl_to_tp), fmt(e.sl_min_points)) },
            fmt(e.max_spread_points)
        ));
        out
    }
}

/// Value of a catalogue measure at this instant; `None` when it cannot be computed from
/// the data actually available (never a made-up value).
pub fn measure_value(id: &str, f: &TickFeatures, ctx: &MarketContext, ind: &IndicatorParams) -> Option<f64> {
    for (w, ms) in WINDOWS {
        if let Some(name) = id.strip_suffix(&format!("_{w}")) {
            let x = f.w(ms);
            if x.ticks < 2 {
                return None;
            }
            return Some(match name {
                "velocity" => x.velocity,
                "acceleration" => x.acceleration,
                "momentum" => x.momentum,
                "imbalance" => x.imbalance,
                "micro_volatility" => x.micro_volatility,
                "oscillation" => x.oscillation,
                "persistence" => x.persistence,
                "frequency" => x.frequency,
                "range" => x.range,
                "range_position" => x.range_position,
                "displacement" => x.displacement,
                "breakout" => x.breakout as f64,
                "reversal" => x.reversal as f64,
                _ => return None,
            })
            .filter(|v| v.is_finite());
        }
    }
    let bars = ctx.bars.as_slice();
    let v = match id {
        "spread_points" => f.spread_points,
        "spread_z" => f.spread_z,
        "burst" => f.burst,
        "speed_change" => f.speed_change,
        "ema_gap_atr" => (indic::ema(bars, ind.ema_fast)? - indic::ema(bars, ind.ema_slow)?) / indic::atr(bars, 14)?,
        "rsi" => indic::rsi(bars, ind.rsi_period)?,
        "candle_momentum_atr" => indic::momentum_atr(bars, ind.momentum_bars, 14)?,
        "atr_points" => indic::atr(bars, 14)? / crate::named::point_of(f)?,
        "candle_range_position" => {
            let (hi, lo) = indic::range(bars, ind.range_bars)?;
            if hi <= lo {
                return None;
            }
            (((f.bid + f.ask) / 2.0 - lo) / (hi - lo)).clamp(0.0, 1.0)
        }
        "mtf_bias" => ctx.mtf_bias.map(|(s, x)| if s == Side::Buy { x } else { -x }).unwrap_or(0.0),
        "news_blocked" => {
            if ctx.news_blocked {
                1.0
            } else {
                0.0
            }
        }
        "minutes_since_news" => ctx.minutes_since_major_news?,
        _ => return None,
    };
    v.is_finite().then_some(v)
}

/// Result of one side's rules at one instant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SideEval {
    pub fired: bool,
    /// (condition, value seen, holds now, consecutive observations).
    pub conditions: Vec<(String, Option<f64>, bool, u32)>,
}

pub struct RuleStrategy {
    id: String,
    spec: RuleSpec,
    sell: Option<RuleSet>,
    /// Per (symbol, side, condition index): consecutive observations holding.
    counters: Mutex<HashMap<(String, u8, usize), Confirm>>,
    last: Mutex<HashMap<String, (SideEval, SideEval)>>,
}

impl RuleStrategy {
    pub fn new(id: &str, spec: RuleSpec) -> Result<RuleStrategy, String> {
        if !valid_custom_id(id) {
            return Err(format!("identifiant « {id} » invalide (custom_ suivi de a-z, 0-9, _ ; 48 au plus)"));
        }
        spec.validate()?;
        let sell = spec.effective_sell();
        Ok(RuleStrategy { id: id.to_string(), spec, sell, counters: Mutex::default(), last: Mutex::default() })
    }

    pub fn spec(&self) -> &RuleSpec {
        &self.spec
    }

    fn eval_side(&self, side: u8, set: &RuleSet, f: &TickFeatures, ctx: &MarketContext) -> SideEval {
        let mut counters = self.counters.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = Vec::with_capacity(set.conditions.len());
        for (i, c) in set.conditions.iter().enumerate() {
            let v = measure_value(&c.measure, f, ctx, &self.spec.indicators);
            let now = v.is_some_and(|x| c.op.test(x, c.value, c.value2));
            let n = counters.entry((f.symbol.clone(), side, i)).or_default().observe("", if now { 1 } else { 0 }, f.ts_ms, self.spec.persist_max_gap_ms);
            let holds = now && n >= c.persist.max(1);
            rows.push((c.describe(), v, holds, n));
        }
        let fired = match set.combine {
            Combine::All => !rows.is_empty() && rows.iter().all(|r| r.2),
            Combine::Any => rows.iter().any(|r| r.2),
        };
        SideEval { fired, conditions: rows }
    }

    /// Both sides' evaluation (also used by Quick Lab to show why nothing fires).
    pub fn explain(&self, f: &TickFeatures, ctx: &MarketContext) -> (SideEval, SideEval) {
        let empty = SideEval { fired: false, conditions: Vec::new() };
        let b = self.spec.buy.as_ref().map(|s| self.eval_side(0, s, f, ctx)).unwrap_or_else(|| empty.clone());
        let s = self.sell.as_ref().map(|s| self.eval_side(1, s, f, ctx)).unwrap_or(empty);
        (b, s)
    }
}

impl TickStrategy for RuleStrategy {
    fn id(&self) -> &str {
        &self.id
    }
    fn name(&self) -> &str {
        &self.spec.name
    }
    fn description(&self) -> &str {
        &self.spec.description
    }
    fn params(&self) -> serde_json::Value {
        serde_json::to_value(&self.spec).unwrap_or_default()
    }
    fn set_params(&mut self, v: &serde_json::Value) -> Result<(), String> {
        let spec: RuleSpec = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        spec.validate()?;
        self.sell = spec.effective_sell();
        self.spec = spec;
        self.counters.lock().unwrap_or_else(|e| e.into_inner()).clear();
        Ok(())
    }
    fn no_individual_stop(&self) -> bool {
        self.spec.exits.no_individual_stop
    }
    fn diagnostics(&self) -> Option<serde_json::Value> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        Some(json!({ "last": last.iter().map(|(k, (b, s))| json!({ "symbol": k, "buy": b, "sell": s })).collect::<Vec<_>>() }))
    }
    fn evaluate(&self, f: &TickFeatures, ctx: &MarketContext) -> Option<TickSignal> {
        if f.degraded || !self.spec.exits.spread_ok(f) {
            // Counters restart: a degraded instant breaks the persistence.
            self.counters.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| k.0 != f.symbol);
            return None;
        }
        let (b, s) = self.explain(f, ctx);
        let side = match (b.fired, s.fired) {
            (true, false) => Side::Buy,
            (false, true) => Side::Sell,
            _ => {
                self.last.lock().unwrap_or_else(|e| e.into_inner()).insert(f.symbol.clone(), (b, s));
                return None;
            }
        };
        let rows = if side == Side::Buy { &b.conditions } else { &s.conditions };
        let reason = rows.iter().filter(|r| r.2).map(|r| format!("{} ({})", r.0, r.1.map(fmt).unwrap_or_else(|| "-".into()))).collect::<Vec<_>>().join(" ; ");
        let evidence = rows.iter().zip(if side == Side::Buy { self.spec.buy.clone() } else { self.sell.clone() }.unwrap_or_default().conditions).filter_map(|(r, c)| r.1.map(|v| (c.measure.clone(), v))).collect();
        self.last.lock().unwrap_or_else(|e| e.into_inner()).insert(f.symbol.clone(), (b.clone(), s.clone()));
        let (tp, sl) = self.spec.exits.distances(f);
        Some(TickSignal {
            strategy_id: self.id.clone(),
            side,
            strength: 0.6,
            tp_points: tp,
            sl_points: sl,
            reason: format!("{} — {}: {reason}", self.spec.name, if side == Side::Buy { "achat" } else { "vente" }),
            evidence,
            invalidation: "une des conditions de la règle cesse d'être vraie".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{FeatureConfig, TickWindows};
    use crate::RichTick;

    const PT: f64 = 0.00001;

    fn feats(ts0: i64, step_pts: f64) -> TickFeatures {
        let mut ws = TickWindows::new(FeatureConfig::default(), PT);
        for i in 0..60 {
            let bid = 1.1 + i as f64 * step_pts * PT;
            ws.push(&RichTick::basic(ts0 + i * 100, bid, bid + 2.0 * PT));
        }
        let mut f = ws.features().unwrap();
        f.symbol = "EURUSD".into();
        f
    }

    fn cond(measure: &str, op: Op, value: f64, persist: u32) -> Condition {
        Condition { measure: measure.into(), op, value, value2: 0.0, persist }
    }

    fn spec() -> RuleSpec {
        RuleSpec {
            name: "Vitesse qui persiste".into(),
            buy: Some(RuleSet { combine: Combine::All, conditions: vec![cond("velocity_2s", Op::Gt, 3.0, 3), cond("spread_points", Op::Lt, 10.0, 0)] }),
            mirror_sell: true,
            ..Default::default()
        }
    }

    #[test]
    fn validation_refuses_what_cannot_run() {
        assert!(spec().validate().is_ok());
        let mut s = spec();
        s.buy.as_mut().unwrap().conditions.push(cond("magic", Op::Gt, 1.0, 0));
        assert!(s.validate().unwrap_err().contains("mesure inconnue"));
        let mut s = spec();
        s.buy.as_mut().unwrap().conditions.push(cond("velocity_2s", Op::Lt, 1.0, 0));
        assert!(s.validate().unwrap_err().contains("contradictoires"), "velocity > 3 and < 1");
        let mut s = spec();
        s.buy = None;
        assert!(s.validate().is_err());
        let mut s = spec();
        s.buy.as_mut().unwrap().conditions[0].value = f64::NAN;
        assert!(s.validate().is_err());
        assert!(RuleStrategy::new("custom_Bad Id", spec()).is_err());
        assert!(RuleStrategy::new("tick_momentum", spec()).is_err());
        // Round trip through the generic builder.
        let b = crate::strategies::build_tick_strategy("custom_vitesse", &serde_json::to_value(spec()).unwrap()).unwrap();
        assert_eq!(b.name(), "Vitesse qui persiste");
    }

    #[test]
    fn mirror_flips_signed_measures_only() {
        let s = spec().effective_sell().unwrap();
        assert_eq!(s.conditions[0], cond("velocity_2s", Op::Lt, -3.0, 3));
        assert_eq!(s.conditions[1], cond("spread_points", Op::Lt, 10.0, 0), "spread is the same for both sides");
        let rsi = cond("rsi", Op::Gt, 60.0, 0).mirrored();
        assert_eq!((rsi.op, rsi.value), (Op::Lt, 40.0));
        let d = spec().describe();
        assert!(d[0].starts_with("ACHETER lorsque Vitesse des ticks 2s > 3 pendant 3 observations ET Spread < 10"), "{}", d[0]);
        assert!(d[1].starts_with("VENDRE lorsque Vitesse des ticks 2s < -3"), "{}", d[1]);
    }

    #[test]
    fn persistence_is_counted_over_consecutive_observations() {
        let r = RuleStrategy::new("custom_vitesse", spec()).unwrap();
        let ctx = MarketContext::default();
        // 5 pts per 100 ms = 50 pts/s up.
        assert!(r.evaluate(&feats(1_000_000, 5.0), &ctx).is_none(), "1st observation");
        assert!(r.evaluate(&feats(1_001_000, 5.0), &ctx).is_none(), "2nd observation");
        let s = r.evaluate(&feats(1_002_000, 5.0), &ctx).expect("3rd consecutive observation");
        assert_eq!(s.side, Side::Buy);
        assert!(s.reason.contains("Vitesse des ticks 2s > 3"), "{}", s.reason);
        // Mirrored: a down-move confirmed 3 times gives SELL (the buy counter restarts).
        for k in 0..2 {
            assert!(r.evaluate(&feats(1_010_000 + k * 1_000, -5.0), &ctx).is_none());
        }
        assert_eq!(r.evaluate(&feats(1_012_000, -5.0), &ctx).unwrap().side, Side::Sell);
        // A gap longer than persist_max_gap_ms breaks the series.
        let r = RuleStrategy::new("custom_vitesse", spec()).unwrap();
        r.evaluate(&feats(1_000_000, 5.0), &ctx);
        r.evaluate(&feats(1_001_000, 5.0), &ctx);
        assert!(r.evaluate(&feats(1_020_000, 5.0), &ctx).is_none(), "20 s later is not consecutive");
    }

    #[test]
    fn unavailable_measures_never_hold() {
        // RSI needs candles: without history the condition is false, not assumed.
        let s = RuleSpec { name: "RSI".into(), buy: Some(RuleSet { combine: Combine::All, conditions: vec![cond("rsi", Op::Lt, 101.0, 0)] }), ..Default::default() };
        let r = RuleStrategy::new("custom_rsi", s).unwrap();
        let (b, _) = r.explain(&feats(1_000_000, 1.0), &MarketContext::default());
        assert!(!b.fired);
        assert_eq!(b.conditions[0].1, None);
    }
}
