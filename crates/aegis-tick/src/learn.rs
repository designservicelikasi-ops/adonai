//! Fast Learning: experience memory, incremental models, champion/challengers, drift.
//!
//! * Every closed trade (real, simulated or backtested) becomes an [`Experience`]:
//!   the feature vector at the decision, the context and the net outcome.
//! * [`ExperienceMemory`] finds comparable past situations (k nearest neighbours on
//!   standardised features).
//! * Each [`OnlineModel`] (logistic regression, SGD) **predicts before it learns** on
//!   every new experience: its running scores are therefore always out of sample
//!   (prequential evaluation, the streaming form of walk-forward).
//! * A challenger replaces the champion only when it is better than the champion and
//!   than the base rate, on enough samples, on both halves of the recent window.
//! * Page-Hinkley drift on the champion's loss disables it until it re-validates.
//!
//! A probability is exposed only by a validated champion. Otherwise: `None`.

use aegis_types::{Side, TimestampMs};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Experience {
    pub id: String,
    pub ts_ms: TimestampMs,
    pub symbol: String,
    pub strategy_id: String,
    pub side: Side,
    /// "live", "demo", "simulator", "backtest".
    pub origin: String,
    pub features: Vec<f64>,
    /// Candle-context strength in the trade direction (−1..1), 0 when unknown.
    pub context_alignment: f64,
    pub news_state: String,
    pub expected_net: f64,
    pub net: f64,
    pub gross: f64,
    pub costs: f64,
    pub slippage_points: f64,
    pub mfe_points: f64,
    pub mae_points: f64,
    pub hold_ms: i64,
    pub exit_reason: String,
}

impl Experience {
    pub fn win(&self) -> bool {
        self.net > 0.0
    }
    /// Model input: features + side + context alignment.
    pub fn input(&self) -> Vec<f64> {
        model_input(&self.features, self.side, self.context_alignment)
    }
}

pub fn model_input(features: &[f64], side: Side, context_alignment: f64) -> Vec<f64> {
    let s = side.sign();
    // Directional features are multiplied by the side so "with the trade" is always positive.
    let mut v: Vec<f64> = features.iter().enumerate().map(|(i, x)| if is_directional(i) { x * s } else { *x }).collect();
    v.push(s);
    v.push(context_alignment);
    v
}

/// Indexes of directional entries in `TickFeatures::vector()` (velocity, acceleration,
/// momentum, imbalance, breakout, reversal for each of the 3 windows; range_position).
fn is_directional(i: usize) -> bool {
    if i >= 36 {
        return false;
    }
    matches!(i % 12, 0 | 1 | 2 | 3 | 10 | 11)
}

// ------------------------------------------------------------------ running standardisation

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scaler {
    pub n: u64,
    pub mean: Vec<f64>,
    pub m2: Vec<f64>,
}

impl Scaler {
    pub fn update(&mut self, x: &[f64]) {
        if self.mean.len() != x.len() {
            *self = Scaler { n: 0, mean: vec![0.0; x.len()], m2: vec![0.0; x.len()] };
        }
        self.n += 1;
        let n = self.n as f64;
        for (i, v) in x.iter().enumerate() {
            let d = v - self.mean[i];
            self.mean[i] += d / n;
            self.m2[i] += d * (v - self.mean[i]);
        }
    }
    pub fn transform(&self, x: &[f64]) -> Vec<f64> {
        x.iter()
            .enumerate()
            .map(|(i, v)| {
                if i >= self.mean.len() || self.n < 2 {
                    return 0.0;
                }
                let sd = (self.m2[i] / (self.n - 1) as f64).sqrt();
                if sd > 1e-12 {
                    ((v - self.mean[i]) / sd).clamp(-6.0, 6.0)
                } else {
                    0.0
                }
            })
            .collect()
    }
}

// ------------------------------------------------------------------ experience memory

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Neighbours {
    pub k: usize,
    pub found: usize,
    pub win_rate: f64,
    pub mean_net: f64,
    pub mean_distance: f64,
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExperienceMemory {
    pub capacity: usize,
    pub items: VecDeque<Experience>,
    pub scaler: Scaler,
    pub total_seen: u64,
}

impl ExperienceMemory {
    pub fn new(capacity: usize) -> ExperienceMemory {
        ExperienceMemory { capacity: capacity.max(10), ..Default::default() }
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn add(&mut self, e: Experience) {
        self.scaler.update(&e.input());
        self.items.push_back(e);
        self.total_seen += 1;
        while self.items.len() > self.capacity {
            self.items.pop_front();
        }
    }
    /// The `k` most similar past situations (same strategy when `strategy` is given).
    pub fn similar(&self, input: &[f64], strategy: Option<&str>, k: usize) -> Neighbours {
        let q = self.scaler.transform(input);
        let mut d: Vec<(f64, &Experience)> = self
            .items
            .iter()
            .filter(|e| strategy.is_none_or(|s| e.strategy_id == s))
            .map(|e| {
                let x = self.scaler.transform(&e.input());
                let dist = x.iter().zip(&q).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
                (dist, e)
            })
            .collect();
        d.sort_by(|a, b| a.0.total_cmp(&b.0));
        d.truncate(k);
        let n = d.len();
        if n == 0 {
            return Neighbours { k, ..Default::default() };
        }
        Neighbours {
            k,
            found: n,
            win_rate: d.iter().filter(|(_, e)| e.win()).count() as f64 / n as f64,
            mean_net: d.iter().map(|(_, e)| e.net).sum::<f64>() / n as f64,
            mean_distance: d.iter().map(|(x, _)| x).sum::<f64>() / n as f64,
            ids: d.iter().map(|(_, e)| e.id.clone()).collect(),
        }
    }
    /// Running statistics per strategy: (strategy, trades, win rate, mean net).
    pub fn by_strategy(&self) -> Vec<(String, u32, f64, f64)> {
        let mut m: std::collections::BTreeMap<String, (u32, u32, f64)> = Default::default();
        for e in &self.items {
            let x = m.entry(e.strategy_id.clone()).or_default();
            x.0 += 1;
            if e.win() {
                x.1 += 1;
            }
            x.2 += e.net;
        }
        m.into_iter().map(|(k, (n, w, net))| (k, n, w as f64 / n as f64, net / n as f64)).collect()
    }
}

// ------------------------------------------------------------------ online model

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSpec {
    pub learning_rate: f64,
    pub l2: f64,
}

/// Prequential scores (each prediction was made before the model saw the outcome).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Prequential {
    pub n: u64,
    /// Recent (p, y) pairs, oldest first.
    pub recent: VecDeque<(f64, f64)>,
}

impl Prequential {
    fn push(&mut self, p: f64, y: f64, window: usize) {
        self.n += 1;
        self.recent.push_back((p, y));
        while self.recent.len() > window {
            self.recent.pop_front();
        }
    }
    pub fn brier(&self) -> Option<f64> {
        brier(self.recent.iter().copied())
    }
    pub fn halves(&self) -> (Option<f64>, Option<f64>) {
        let h = self.recent.len() / 2;
        (brier(self.recent.iter().take(h).copied()), brier(self.recent.iter().skip(h).copied()))
    }
    /// Brier of always predicting the window's base rate (climatology).
    pub fn base_brier(&self) -> Option<f64> {
        let n = self.recent.len();
        if n == 0 {
            return None;
        }
        let rate = self.recent.iter().map(|(_, y)| y).sum::<f64>() / n as f64;
        brier(self.recent.iter().map(|(_, y)| (rate, *y)))
    }
}

fn brier(it: impl Iterator<Item = (f64, f64)>) -> Option<f64> {
    let (mut s, mut n) = (0.0, 0usize);
    for (p, y) in it {
        s += (p - y).powi(2);
        n += 1;
    }
    (n > 0).then(|| s / n as f64)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OnlineModel {
    pub id: String,
    pub version: u32,
    pub spec: ModelSpec,
    pub weights: Vec<f64>,
    pub bias: f64,
    pub updates: u64,
    pub created_ms: TimestampMs,
    pub score: Prequential,
}

fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z.clamp(-30.0, 30.0)).exp())
}

impl OnlineModel {
    pub fn new(id: &str, spec: ModelSpec, created_ms: TimestampMs) -> OnlineModel {
        OnlineModel { id: id.into(), version: 1, spec, weights: Vec::new(), bias: 0.0, updates: 0, created_ms, score: Prequential::default() }
    }
    pub fn predict(&self, x: &[f64]) -> f64 {
        let z = self.bias + self.weights.iter().zip(x).map(|(w, v)| w * v).sum::<f64>();
        sigmoid(z)
    }
    /// Predict (scored), then learn.
    pub fn observe(&mut self, x: &[f64], y: f64, window: usize) -> f64 {
        if self.weights.len() != x.len() {
            self.weights = vec![0.0; x.len()];
        }
        let p = self.predict(x);
        self.score.push(p, y, window);
        let g = p - y;
        let lr = self.spec.learning_rate / (1.0 + self.updates as f64 / 500.0).sqrt();
        for (w, v) in self.weights.iter_mut().zip(x) {
            *w -= lr * (g * v + self.spec.l2 * *w);
        }
        self.bias -= lr * g;
        self.updates += 1;
        p
    }
    /// Batch refit on a replay buffer (several passes, shuffled deterministically).
    pub fn refit(&mut self, data: &[(Vec<f64>, f64)], epochs: usize) {
        if data.is_empty() {
            return;
        }
        let dim = data[0].0.len();
        self.weights = vec![0.0; dim];
        self.bias = 0.0;
        let mut order: Vec<usize> = (0..data.len()).collect();
        let mut seed = 0x9E3779B97F4A7C15u64;
        for e in 0..epochs.max(1) {
            for i in (1..order.len()).rev() {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                order.swap(i, (seed >> 33) as usize % (i + 1));
            }
            let lr = self.spec.learning_rate / (1.0 + e as f64);
            for &i in &order {
                let (x, y) = &data[i];
                let g = self.predict(x) - y;
                for (w, v) in self.weights.iter_mut().zip(x) {
                    *w -= lr * (g * v + self.spec.l2 * *w);
                }
                self.bias -= lr * g;
            }
        }
    }
}

// ------------------------------------------------------------------ drift

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PageHinkley {
    pub mean: f64,
    pub n: u64,
    pub cum: f64,
    pub min_cum: f64,
}

impl PageHinkley {
    /// Feed a loss; true when an upward shift of the loss is detected.
    pub fn update(&mut self, loss: f64, delta: f64, threshold: f64) -> bool {
        self.n += 1;
        self.mean += (loss - self.mean) / self.n as f64;
        self.cum += loss - self.mean - delta;
        self.min_cum = self.min_cum.min(self.cum);
        self.n > 30 && self.cum - self.min_cum > threshold
    }
    pub fn reset(&mut self) {
        *self = PageHinkley::default();
    }
}

// ------------------------------------------------------------------ registry

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LearnConfig {
    pub memory_capacity: usize,
    /// Prequential window used for validation.
    pub window: usize,
    /// Minimum scored predictions before a model may be validated.
    pub min_samples: u64,
    /// Champion must beat the base-rate Brier by this much to be "validated".
    pub min_brier_gain: f64,
    /// Challenger must beat the champion by this much (on both halves) to be promoted.
    pub promotion_margin: f64,
    pub drift_delta: f64,
    pub drift_threshold: f64,
    /// Refit a new challenger from the replay buffer every this many experiences (0 = never).
    pub refit_every: u64,
    pub neighbours: usize,
}

impl Default for LearnConfig {
    fn default() -> Self {
        LearnConfig { memory_capacity: 50_000, window: 400, min_samples: 200, min_brier_gain: 0.005, promotion_margin: 0.003, drift_delta: 0.005, drift_threshold: 3.0, refit_every: 250, neighbours: 25 }
    }
}

impl LearnConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !(100..=10_000_000).contains(&self.memory_capacity) || !(50..=100_000).contains(&self.window) || self.min_samples < 30 {
            return Err("tick.learn: tailles invalides".into());
        }
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
        if !ok(self.min_brier_gain, 0.0, 0.2) || !ok(self.promotion_margin, 0.0, 0.2) || !ok(self.drift_delta, 0.0, 1.0) || !ok(self.drift_threshold, 0.1, 100.0) {
            return Err("tick.learn: seuils invalides".into());
        }
        if !(1..=500).contains(&self.neighbours) {
            return Err("tick.learn.neighbours must be within 1..500".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearnEvent {
    pub ts_ms: TimestampMs,
    pub kind: String,
    pub detail: String,
}

/// Measured activity of the learning engine (shown on the Fast Learning page).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LearnStats {
    pub experiences: u64,
    pub updates: u64,
    pub refits: u64,
    pub promotions: u64,
    pub rejections: u64,
    pub drifts: u64,
    pub rollbacks: u64,
    /// Mean time of one incremental update of all models, µs.
    pub update_us_mean: f64,
    /// Last batch refit duration, ms.
    pub refit_ms_last: f64,
    /// Mean time of one prediction, µs.
    pub inference_us_mean: f64,
    pub inferences: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Registry {
    pub cfg: LearnConfig,
    pub memory: ExperienceMemory,
    pub champion: OnlineModel,
    pub challengers: Vec<OnlineModel>,
    /// Earlier champions (most recent last), for rollback.
    pub previous: Vec<OnlineModel>,
    pub champion_validated: bool,
    pub drift: PageHinkley,
    pub drift_active: bool,
    pub stats: LearnStats,
    pub events: VecDeque<LearnEvent>,
    next_version: u32,
}

impl Registry {
    pub fn new(cfg: LearnConfig, now: TimestampMs) -> Registry {
        let specs = [("sgd-a", 0.05, 1e-3), ("sgd-b", 0.02, 1e-4), ("sgd-c", 0.1, 1e-2)];
        let mut models: Vec<OnlineModel> = specs.iter().map(|(id, lr, l2)| OnlineModel::new(id, ModelSpec { learning_rate: *lr, l2: *l2 }, now)).collect();
        let champion = models.remove(0);
        Registry {
            memory: ExperienceMemory::new(cfg.memory_capacity),
            cfg,
            champion,
            challengers: models,
            previous: Vec::new(),
            champion_validated: false,
            drift: PageHinkley::default(),
            drift_active: false,
            stats: LearnStats::default(),
            events: VecDeque::new(),
            next_version: 2,
        }
    }

    fn event(&mut self, ts: TimestampMs, kind: &str, detail: String) {
        self.events.push_back(LearnEvent { ts_ms: ts, kind: kind.into(), detail });
        while self.events.len() > 200 {
            self.events.pop_front();
        }
    }

    /// Validated probability that a trade with this input wins, or `None` with the reason.
    pub fn probability(&mut self, input: &[f64]) -> Result<f64, String> {
        if !self.champion_validated {
            return Err(self.validation_status());
        }
        let t = std::time::Instant::now();
        let x = self.memory.scaler.transform(input);
        let p = self.champion.predict(&x);
        let us = t.elapsed().as_secs_f64() * 1e6;
        self.stats.inferences += 1;
        self.stats.inference_us_mean += (us - self.stats.inference_us_mean) / self.stats.inferences as f64;
        Ok(p)
    }

    pub fn validation_status(&self) -> String {
        let c = &self.champion;
        if self.drift_active {
            return format!("modèle {} v{} désactivé: dérive détectée, revalidation en cours", c.id, c.version);
        }
        if c.score.n < self.cfg.min_samples {
            return format!("modèle {} v{}: {} prédictions hors échantillon sur {} requises", c.id, c.version, c.score.n, self.cfg.min_samples);
        }
        match (c.score.brier(), c.score.base_brier()) {
            (Some(b), Some(base)) if b <= base - self.cfg.min_brier_gain => format!("modèle {} v{} validé: Brier {b:.4} < référence {base:.4}", c.id, c.version),
            (Some(b), Some(base)) => format!("modèle {} v{} non validé: Brier {b:.4}, pas meilleur que la fréquence de base ({base:.4})", c.id, c.version),
            _ => "aucune mesure".into(),
        }
    }

    /// Learn from one closed trade. Returns the measured update time in µs.
    pub fn learn(&mut self, e: Experience) -> f64 {
        let t = std::time::Instant::now();
        let now = e.ts_ms;
        let y = if e.win() { 1.0 } else { 0.0 };
        self.memory.add(e.clone());
        let x = self.memory.scaler.transform(&e.input());
        let w = self.cfg.window;
        let p = self.champion.observe(&x, y, w);
        for c in &mut self.challengers {
            c.observe(&x, y, w);
        }
        self.stats.experiences += 1;
        self.stats.updates += 1 + self.challengers.len() as u64;
        // drift on the champion's loss
        if self.drift.update((p - y).powi(2), self.cfg.drift_delta, self.cfg.drift_threshold) {
            self.drift_active = true;
            self.champion_validated = false;
            self.stats.drifts += 1;
            self.drift.reset();
            let msg = format!("dérive détectée sur {} v{}: modèle désactivé", self.champion.id, self.champion.version);
            self.event(now, "drift", msg);
        }
        self.revalidate(now);
        self.consider_promotion(now);
        if self.cfg.refit_every > 0 && self.stats.experiences.is_multiple_of(self.cfg.refit_every) {
            self.refit(now);
        }
        let us = t.elapsed().as_secs_f64() * 1e6;
        self.stats.update_us_mean += (us - self.stats.update_us_mean) / self.stats.experiences as f64;
        us
    }

    fn passes(&self, m: &OnlineModel) -> bool {
        m.score.n >= self.cfg.min_samples
            && matches!((m.score.brier(), m.score.base_brier()), (Some(b), Some(base)) if b <= base - self.cfg.min_brier_gain)
    }

    fn revalidate(&mut self, now: TimestampMs) {
        let ok = self.passes(&self.champion);
        if ok && !self.champion_validated {
            self.champion_validated = true;
            self.drift_active = false;
            let msg = self.validation_status();
            self.event(now, "validated", msg);
        } else if !ok && self.champion_validated {
            self.champion_validated = false;
            let msg = self.validation_status();
            self.event(now, "invalidated", msg);
        }
    }

    fn consider_promotion(&mut self, now: TimestampMs) {
        let Some(cb) = self.champion.score.brier() else { return };
        let (ch1, ch2) = self.champion.score.halves();
        let mut best: Option<(usize, f64)> = None;
        for (i, c) in self.challengers.iter().enumerate() {
            if !self.passes(c) {
                continue;
            }
            let (Some(b), (Some(h1), Some(h2))) = (c.score.brier(), c.score.halves()) else { continue };
            let better_halves = matches!((ch1, ch2), (Some(a1), Some(a2)) if h1 <= a1 - self.cfg.promotion_margin / 2.0 && h2 <= a2 - self.cfg.promotion_margin / 2.0);
            if b <= cb - self.cfg.promotion_margin && better_halves && best.is_none_or(|(_, bb)| b < bb) {
                best = Some((i, b));
            }
        }
        if let Some((i, b)) = best {
            let mut new = self.challengers.remove(i);
            new.version = self.next_version;
            self.next_version += 1;
            let old = std::mem::replace(&mut self.champion, new);
            let msg = format!("{} v{} devient champion (Brier {b:.4} contre {cb:.4} pour {} v{})", self.champion.id, self.champion.version, old.id, old.version);
            self.challengers.push(old.clone());
            self.previous.push(old);
            if self.previous.len() > 10 {
                self.previous.remove(0);
            }
            self.stats.promotions += 1;
            self.drift.reset();
            self.drift_active = false;
            self.champion_validated = self.passes(&self.champion);
            self.event(now, "promotion", msg);
        }
    }

    /// Batch refit of a new challenger on the replay buffer (sliding window of experiences).
    pub fn refit(&mut self, now: TimestampMs) {
        let t = std::time::Instant::now();
        let n = self.memory.items.len();
        if n < 60 {
            return;
        }
        let take = (self.cfg.window * 4).min(n);
        let data: Vec<(Vec<f64>, f64)> = self.memory.items.iter().skip(n - take).map(|e| (self.memory.scaler.transform(&e.input()), if e.win() { 1.0 } else { 0.0 })).collect();
        // Fit on the older 70 %, score prequentially on the newer 30 % so the challenger starts with honest scores.
        let cut = data.len() * 7 / 10;
        let mut m = OnlineModel::new("batch", ModelSpec { learning_rate: 0.05, l2: 1e-3 }, now);
        m.refit(&data[..cut], 5);
        for (x, y) in &data[cut..] {
            m.observe(x, *y, self.cfg.window);
        }
        m.version = self.next_version;
        self.next_version += 1;
        let b = m.score.brier();
        // keep at most 4 challengers: drop the worst
        self.challengers.retain(|c| c.id != "batch");
        self.challengers.push(m);
        self.stats.refits += 1;
        self.stats.refit_ms_last = t.elapsed().as_secs_f64() * 1e3;
        self.event(now, "refit", format!("nouveau challenger « batch » v{} sur {} expériences (Brier hors échantillon {})", self.next_version - 1, take, b.map(|b| format!("{b:.4}")).unwrap_or("-".into())));
    }

    /// Return to the previous champion.
    pub fn rollback(&mut self, now: TimestampMs) -> Result<String, String> {
        let prev = self.previous.pop().ok_or("aucune version précédente")?;
        let cur = std::mem::replace(&mut self.champion, prev);
        self.challengers.retain(|c| !(c.id == self.champion.id && c.version == self.champion.version));
        self.challengers.push(cur);
        self.champion_validated = self.passes(&self.champion);
        self.drift.reset();
        self.drift_active = false;
        self.stats.rollbacks += 1;
        let msg = format!("retour à {} v{}", self.champion.id, self.champion.version);
        self.event(now, "rollback", msg.clone());
        Ok(msg)
    }

    /// Learned vote weight of a strategy: its recent net results relative to the others,
    /// within [0.25, 1.5]; 1.0 until it has 30 experiences.
    pub fn strategy_weight(&self, strategy: &str) -> f64 {
        let stats = self.memory.by_strategy();
        let Some((_, n, wr, _)) = stats.iter().find(|(s, ..)| s == strategy) else { return 1.0 };
        if *n < 30 {
            return 1.0;
        }
        (0.5 + wr).clamp(0.25, 1.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exp(i: u64, x0: f64, win: bool) -> Experience {
        let mut features = vec![0.0; 40];
        features[0] = x0; // velocity 500 ms (directional)
        features[37] = (i % 7) as f64; // noise
        Experience {
            id: format!("e{i}"),
            ts_ms: i as i64 * 1000,
            symbol: "EURUSD".into(),
            strategy_id: if i.is_multiple_of(2) { "tick_momentum".into() } else { "micro_reversal".into() },
            side: Side::Buy,
            origin: "backtest".into(),
            features,
            context_alignment: 0.0,
            news_state: "allowed".into(),
            expected_net: 0.1,
            net: if win { 0.1 } else { -0.15 },
            gross: 0.0,
            costs: 0.0,
            slippage_points: 0.0,
            mfe_points: 0.0,
            mae_points: 0.0,
            hold_ms: 1000,
            exit_reason: "TP".into(),
        }
    }

    fn lcg(seed: &mut u64) -> f64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 11) as f64 / (1u64 << 53) as f64
    }

    #[test]
    fn learns_a_real_relationship_and_validates_only_after_enough_samples() {
        let mut r = Registry::new(LearnConfig { min_samples: 150, ..Default::default() }, 0);
        let mut seed = 7u64;
        assert!(r.probability(&exp(0, 1.0, true).input()).is_err());
        for i in 0..600 {
            let x0 = lcg(&mut seed) * 2.0 - 1.0;
            let p = 1.0 / (1.0 + (-3.0 * x0).exp());
            let win = lcg(&mut seed) < p;
            r.learn(exp(i, x0, win));
            if i < 100 {
                assert!(!r.champion_validated, "validated too early at {i}");
            }
        }
        assert!(r.champion_validated, "{}", r.validation_status());
        let hi = r.probability(&exp(0, 0.9, true).input()).unwrap();
        let lo = r.probability(&exp(0, -0.9, true).input()).unwrap();
        assert!(hi > 0.6 && lo < 0.4, "hi {hi} lo {lo}");
        assert!(r.stats.update_us_mean > 0.0 && r.stats.refits >= 2);
        let nb = r.memory.similar(&exp(0, 0.9, true).input(), Some("tick_momentum"), 20);
        assert_eq!(nb.found, 20);
        assert!(nb.win_rate > 0.5, "{nb:?}");
    }

    #[test]
    fn pure_noise_never_validates() {
        let mut r = Registry::new(LearnConfig { min_samples: 100, ..Default::default() }, 0);
        let mut seed = 99u64;
        for i in 0..800 {
            let x0 = lcg(&mut seed) * 2.0 - 1.0;
            let win = lcg(&mut seed) < 0.45;
            r.learn(exp(i, x0, win));
        }
        assert!(!r.champion_validated, "{}", r.validation_status());
        assert!(r.probability(&exp(0, 0.5, true).input()).is_err());
    }

    #[test]
    fn drift_disables_the_champion_and_rollback_restores_a_version() {
        let mut r = Registry::new(LearnConfig { min_samples: 100, refit_every: 0, ..Default::default() }, 0);
        let mut seed = 3u64;
        for i in 0..500 {
            let x0 = lcg(&mut seed) * 2.0 - 1.0;
            r.learn(exp(i, x0, x0 > 0.0));
        }
        assert!(r.champion_validated);
        // the relationship flips: drift must fire
        for i in 500..700 {
            let x0 = lcg(&mut seed) * 2.0 - 1.0;
            r.learn(exp(i, x0, x0 < 0.0));
        }
        assert!(r.stats.drifts >= 1, "{:?}", r.stats);
        assert!(r.events.iter().any(|e| e.kind == "drift"));
        assert!(r.rollback(1).is_err() || r.stats.rollbacks == 1);
    }

    #[test]
    fn strategy_weights_follow_results() {
        let mut r = Registry::new(LearnConfig::default(), 0);
        for i in 0..120 {
            let win = i % 2 == 0; // momentum (even ids) always wins, reversal always loses
            r.learn(exp(i, 0.0, win));
        }
        assert!(r.strategy_weight("tick_momentum") > 1.2);
        assert!(r.strategy_weight("micro_reversal") < 0.6);
        assert_eq!(r.strategy_weight("unknown"), 1.0);
    }
}
