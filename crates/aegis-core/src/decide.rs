//! From a closed candle to an order: strategy signal, engine checks, costs,
//! risk assessment, persistence and (only when everything passes) execution.

use crate::engine::{evidence_key, Engine};
use crate::view::{DecisionView, ForwardStats};
use aegis_data::DecisionRecord;
use aegis_market::ClosedBar;
use aegis_risk::{Check, RiskContext, TradeProposal};
use aegis_strategy::{window, OpenView, SignalIntent, StrategyAction, StrategyStage};
use aegis_types::*;
use serde_json::json;

/// Where an entry proposal comes from.
pub(crate) struct EntrySource {
    pub strategy_id: String,
    pub stage: StrategyStage,
    pub regimes_ok: bool,
    pub regime: Regime,
    /// Set for tick decisions (AEGIS 3.0 tick-first pipeline).
    pub tick: Option<TickEntry>,
    /// Set when the strategy was launched by hand by the user (Strategy Studio).
    pub launch: Option<LaunchRef>,
}

/// What the entry pipeline needs to know about a manual launch.
#[derive(Debug, Clone)]
pub(crate) struct LaunchRef {
    pub launch_id: String,
    /// Apply the probability threshold and the expected-net check (off by default).
    pub probability_gate: bool,
    pub account_kind: crate::studio::LaunchKind,
}

/// What a tick decision brings to the common entry pipeline.
pub(crate) struct TickEntry {
    pub decision: aegis_tick::Decision,
    /// Probability from the validated Fast Learning champion, or why there is none.
    pub learned_probability: Result<f64, String>,
    pub features: Vec<f64>,
    pub context_alignment: f64,
    pub news_state: String,
    pub virtual_sl: bool,
    pub emergency_sl_multiple: f64,
    /// HIGH RISK option of the strategy: no tight stop; the broker keeps the emergency stop.
    pub no_individual_stop: bool,
    pub launch_id: Option<String>,
    pub sub_strategy: Option<String>,
}

/// Summary returned by the entry pipeline.
#[derive(Debug, Clone)]
pub(crate) struct DecisionOutcome {
    pub decision_id: String,
    pub outcome: String,
    pub failures: Vec<String>,
    pub cid: Option<String>,
}

fn check(name: &str, passed: bool, detail: impl Into<String>) -> Check {
    Check { name: name.to_string(), passed, detail: detail.into() }
}

impl Engine {
    pub(crate) async fn load_forward(&mut self) {
        let kind = if self.terminal() == Some(TerminalKind::Simulator) { "simulator" } else { "mt5" };
        self.forward.clear();
        let ids: Vec<String> = self.strategies.iter().map(|s| s.strategy.meta().id.clone()).collect();
        for id in ids {
            if let Ok(Some(f)) = self.store.kv_get::<ForwardStats>(&format!("forward:{kind}:{id}")).await {
                self.forward.insert(id, f);
            }
        }
    }

    pub(crate) async fn on_closed_bar(&mut self, bar: ClosedBar) {
        let origin = self.origin();
        if self.db_ok {
            if let Err(e) = self.store.insert_candles(&bar.symbol, bar.timeframe, origin, &[bar.candle]).await {
                self.db_failed(&e.to_string());
            }
        }
        self.tick_context_dirty(&bar.symbol);
        let bars = self.market.candles(&bar.symbol, bar.timeframe);

        // Model inference on the bar that just closed.
        if let Some(l) = self.model.as_mut() {
            if l.artifact.symbol == bar.symbol && l.artifact.timeframe == bar.timeframe.as_str() {
                if let Some(f) = aegis_learning::compute_features(window(&bars)) {
                    if let Some(p) = l.artifact.predict(&f) {
                        l.monitor.on_bar(bar.candle.open_ts, bar.candle.close, &f, p);
                    }
                }
            }
        }

        if !self.cfg.engine.signal_timeframes.contains(&bar.timeframe) {
            return;
        }
        self.refresh_entry_state(&bar.symbol, bar.timeframe);
        self.scan_bar(&bar.symbol, bar.timeframe).await;
        self.shadow_bar(&bar.symbol, bar.timeframe);
        for idx in 0..self.strategies.len() {
            let (id, runs) = {
                let s = &self.strategies[idx];
                let m = s.strategy.meta();
                (m.id.clone(), s.enabled && s.stage != StrategyStage::Disabled && m.supports_timeframe(bar.timeframe) && m.supports_symbol(&bar.symbol))
            };
            if !runs {
                continue;
            }
            let held = self.positions.iter().find(|p| p.symbol == bar.symbol && self.owners.get(&p.ticket) == Some(&id)).cloned();
            let view = held.as_ref().map(|p| OpenView {
                side: p.side,
                entry_price: p.price_open,
                bars_held: ((bar.candle.open_ts - p.open_ts).max(0) / bar.timeframe.millis()) as usize,
            });
            match self.strategies[idx].strategy.evaluate(window(&bars), view.as_ref()) {
                StrategyAction::Enter(intent) => {
                    self.strategies[idx].signals += 1;
                    self.handle_entry(idx, &bar.symbol, bar.timeframe, bar.candle.open_ts, intent).await;
                }
                StrategyAction::Exit { reason } => {
                    if let Some(p) = held {
                        let d = self.permit(aegis_autonomy::Capability::ClosePositions, aegis_autonomy::Requester::Strategy);
                        if self.mode.can_execute() && !d.allowed {
                            self.permission_event("denied", "commander", Some(&d), format!("sortie {id} sur {}", p.ticket)).await;
                        } else if self.mode.can_execute() {
                            let _ = self.close_position(&p, None, &format!("sortie de la stratégie {id}: {reason}")).await;
                        } else {
                            self.log("info", "strategy", format!("{id}: signal de sortie sur {} ({reason}) — non exécuté en mode MONITOR", p.symbol));
                        }
                    }
                }
                StrategyAction::None => {}
            }
        }
        self.manage_positions(&bar.symbol, bar.timeframe).await;
    }

    async fn handle_entry(&mut self, idx: usize, symbol: &str, tf: Timeframe, bar_ts: TimestampMs, intent: SignalIntent) {
        let now = now_ms();
        let regime = self.market.snapshot(symbol, now).map(|m| m.regime(tf)).unwrap_or(Regime::Unknown);
        let s = &self.strategies[idx];
        let src = EntrySource { strategy_id: s.strategy.meta().id.clone(), stage: s.stage, regimes_ok: s.strategy.meta().supports_regime(regime), regime, tick: None, launch: None };
        self.handle_entry_from(src, symbol, tf, bar_ts, intent).await;
    }

    /// The single entry pipeline, for candle strategies and tick strategies alike.
    pub(crate) async fn handle_entry_from(&mut self, src: EntrySource, symbol: &str, tf: Timeframe, bar_ts: TimestampMs, intent: SignalIntent) -> DecisionOutcome {
        let started = std::time::Instant::now();
        let now = now_ms();
        let decision_id = new_id("dec");
        let EntrySource { strategy_id, stage, regimes_ok, regime, tick, launch } = src;
        let is_tick = tick.is_some();
        let evidence_tf = if is_tick { "TICK" } else { tf.as_str() };
        let terminal = self.terminal();
        let spec = self.specs.get(symbol).cloned();
        let last = self.market.last_tick(symbol);
        let sign = intent.side.sign();

        // ---- initial stop: strategy / structural / volatility (the risk engine re-sizes the volume).
        let mut intent = intent;
        let stop_plan = match (&spec, &last) {
            _ if is_tick => None,
            (Some(s), Some((t, _))) => {
                let bars = self.market.candles(symbol, tf);
                let entry = if intent.side == Side::Buy { t.ask } else { t.bid };
                let policy = self.risk.config().stops.clone();
                Some(aegis_risk::plan_stop(window(&bars), intent.side, entry, t.spread(), s, intent.sl_distance, intent.tp_distance, &policy))
            }
            _ => None,
        };
        let stops_changed = stop_plan.as_ref().is_some_and(|p| p.changed);
        if let Some(p) = stop_plan.as_ref().filter(|p| p.changed) {
            intent.sl_distance = p.sl_distance;
            intent.tp_distance = p.tp_distance;
        }

        // ---- engine-level checks (recorded with the decision)
        let mut checks = Vec::new();
        let enabled = self.symbol_enabled(symbol);
        checks.push(check("instrument_actif", enabled, if enabled { format!("{symbol} activé") } else { format!("{symbol} désactivé par l'utilisateur: aucune nouvelle entrée") }));
        checks.push(check("base_de_donnees", self.db_ok, if self.db_ok { "base accessible" } else { "base de données indisponible: aucune entrée possible" }));
        match &launch {
            // A strategy the user launched by hand is never refused for its research stage
            // (not Champion, not validated): the launch itself is the user's decision. It must
            // match the account it was launched for.
            Some(l) => {
                let account_ok = match l.account_kind {
                    crate::studio::LaunchKind::Demo => self.mode == Mode::DemoAuto,
                    crate::studio::LaunchKind::Real => self.mode == Mode::LiveAuto,
                    crate::studio::LaunchKind::Forward => self.mode == Mode::Monitor,
                };
                checks.push(check("lancement_manuel", account_ok, format!(
                    "lancement manuel {} ({}) en mode {}{}",
                    l.launch_id,
                    l.account_kind.label(),
                    self.mode.label(),
                    if account_ok { "" } else { ": le mode ne correspond pas au compte du lancement" }
                )));
            }
            None => {
                let stage_ok = match self.mode {
                    Mode::Monitor => true,
                    Mode::DemoAuto => matches!(stage, StrategyStage::Demo | StrategyStage::LiveApproved),
                    Mode::LiveAuto => stage == StrategyStage::LiveApproved,
                };
                checks.push(check("stade_strategie", stage_ok, format!("stratégie au stade « {} » en mode {}", stage.label(), self.mode.label())));
            }
        }
        // Objectives (daily / weekly / monthly targets, loss amount, execution-error pause).
        match self.objectives_block() {
            Some(why) => checks.push(check("objectifs", false, why)),
            None if self.profiles.p.objectives.enabled => checks.push(check("objectifs", true, "objectifs: aucune limite atteinte")),
            None => {}
        }
        checks.push(check("regime_marche", regimes_ok, format!("régime actuel: {}", regime.label())));
        let quality = self.market.quality(symbol, now);
        let blocking: Vec<String> = quality.iter().filter(|i| i.blocks_trading()).map(|i| i.describe()).collect();
        checks.push(check("qualite_donnees", blocking.is_empty(), if blocking.is_empty() { "données de marché valides".to_string() } else { blocking.join("; ") }));
        let busy = self.inflight.values().any(|s| s == symbol);
        checks.push(check("ordre_en_cours", !busy, if busy { "un ordre est déjà en cours sur cet instrument" } else { "aucun ordre en cours" }));
        if let Some(p) = &stop_plan {
            checks.push(check("stop_initial", true, p.reason.clone()));
        }
        let (intel_checks, regime_detail, transition_margin) = self.intelligence_checks(symbol, tf, intent.side, now);
        checks.extend(intel_checks);
        let requester = if self.cfg.brain.applies_to(symbol) { aegis_autonomy::Requester::Brain } else { aegis_autonomy::Requester::Strategy };
        let permission = self.permit(aegis_autonomy::Capability::OpenPositions, requester);
        if self.mode.can_execute() {
            checks.push(check("autonomie", permission.allowed, permission.reason.clone()));
        }

        // AI filter: only a validated model may veto; an unvalidated one is ignored.
        match &self.model {
            _ if is_tick => checks.push(check("filtre_ia", true, "filtre des bougies non applicable à une décision tick")),
            Some(l) if l.artifact.symbol == symbol && l.artifact.timeframe == tf.as_str() => {
                match (l.gate.passed, l.monitor.last_prediction) {
                    (true, Some((ts, p))) if ts == bar_ts => {
                        let agrees = if intent.side == Side::Buy { p >= 0.5 } else { p <= 0.5 };
                        checks.push(check("filtre_ia", agrees, format!("modèle validé {}: probabilité de hausse {:.3}", l.artifact.model_id, p)));
                    }
                    (true, _) => checks.push(check("filtre_ia", false, "modèle validé mais sans prédiction pour cette bougie")),
                    (false, _) => checks.push(check("filtre_ia", true, "modèle non validé: ignoré")),
                }
            }
            _ => checks.push(check("filtre_ia", true, "aucun modèle applicable")),
        }

        // ---- win probability from out-of-sample evidence
        let (win_probability, probability_source) = match self.evidence.get(&evidence_key(&strategy_id, symbol, evidence_tf)) {
            Some(ev) => {
                let usable = ev.origin == DataOrigin::Broker || terminal == Some(TerminalKind::Simulator);
                match (usable, ev.win_probability) {
                    (true, Some(p)) => (Some(p), format!("backtest hors échantillon {}: {}/{} gagnants, borne basse de Wilson", ev.run_id, ev.wins, ev.trades)),
                    (true, None) => (None, format!("backtest {}: seulement {} transactions hors échantillon (minimum 30)", ev.run_id, ev.trades)),
                    (false, _) => (None, "backtest sur données synthétiques: inutilisable avec un vrai broker".to_string()),
                }
            }
            None => (None, "aucun backtest hors échantillon pour cette stratégie/instrument/unité de temps".to_string()),
        };
        // The backtest measured the strategy with ITS stops: it says nothing about an adapted stop.
        let (win_probability, probability_source) = if stops_changed && win_probability.is_some() {
            (None, "backtest mesuré avec les stops de la stratégie: non applicable au stop adapté".to_string())
        } else {
            (win_probability, probability_source)
        };

        // ---- P(TP before SL) from the scenario model; the most prudent validated source wins.
        let (scenario_p, scenario_src) = match &tick {
            // Tick decisions: the validated Fast Learning champion plays the role of the scenario model.
            Some(t) => match &t.learned_probability {
                Ok(p) => (Some(*p), format!("Fast Learning (champion validé hors échantillon): {:.3}", p)),
                Err(why) => (None, format!("Fast Learning: {why}")),
            },
            None => self.scenario_probability(symbol, tf, intent.side, intent.tp_distance, intent.sl_distance),
        };
        let (mut win_probability, mut probability_source) = match (win_probability, scenario_p) {
            (Some(a), Some(b)) if b < a => (Some(b), format!("{scenario_src} (plus prudent que: {probability_source})")),
            (Some(a), Some(_)) => (Some(a), format!("{probability_source} (plus prudent que: {scenario_src})")),
            (None, Some(b)) => (Some(b), scenario_src),
            (Some(a), None) => (Some(a), format!("{probability_source}; {scenario_src}")),
            (None, None) => (None, format!("{probability_source}; {scenario_src}")),
        };

        // ---- micro-profit brain: chooses the target (and maybe a smaller volume) in the net gain range.
        let mut tp_distance = intent.tp_distance;
        let mut sl_distance = intent.sl_distance;
        let mut requested_volume = None;
        let mut probability_raw = None;
        let mut brain_view = None;
        if !is_tick && self.cfg.brain.applies_to(symbol) {
            let (b, view) = self.brain_decide(&strategy_id, symbol, tf, intent.side, intent.sl_distance, intent.tp_distance, now);
            checks.push(check("cerveau", b.passed, b.detail));
            sl_distance = b.sl_distance;
            if let Some(c) = b.pick {
                tp_distance = c.tp_distance;
                requested_volume = Some(c.volume);
                probability_raw = Some(c.probability_raw);
                win_probability = Some(c.probability);
                probability_source = if b.haircut < 1.0 - 1e-9 {
                    format!("cerveau: {} ({:.3} x correction apprise {:.3})", c.probability_source, c.probability_raw, b.haircut)
                } else {
                    format!("cerveau: {}", c.probability_source)
                };
            }
            brain_view = Some(view);
        }

        // ---- economic news: suspended = no entry; caution = a higher probability is required.
        let news = self.news_assessment(symbol, now);
        {
            let rc = self.risk.config();
            let min_p = if intent.side == Side::Buy { rc.buy_min_probability } else { rc.sell_min_probability };
            let margin = self.cfg.news.caution_probability_margin;
            let (ok, detail) = match news.recommendation {
                aegis_news::Recommendation::Allowed => (true, news.reasons.join(" ; ")),
                aegis_news::Recommendation::Suspended => (false, format!("{}: {}", news.recommendation.label(), news.reasons.join(" ; "))),
                aegis_news::Recommendation::Caution => {
                    let needed = (min_p + margin).min(0.99);
                    let ok = win_probability.is_some_and(|p| p >= needed);
                    (ok, format!("{}: {} — probabilité exigée {:.1} %", news.recommendation.label(), news.reasons.join(" ; "), needed * 100.0))
                }
            };
            checks.push(check("actualites", ok, detail));
            if transition_margin > 0.0 {
                let needed = (min_p + transition_margin).min(0.99);
                let ok = win_probability.is_some_and(|p| p >= needed);
                checks.push(check("transition", ok, format!("transition de tendance: probabilité exigée {:.1} %", needed * 100.0)));
            }
        }

        // ---- levels from the real quote
        // Virtual stop mode (tick decisions): the tight stop is managed by the exit intelligence,
        // the broker keeps a wider emergency stop, so the position is never without a limit.
        let broker_sl_distance = match &tick {
            Some(t) if t.virtual_sl => sl_distance * t.emergency_sl_multiple,
            _ => sl_distance,
        };
        let (entry, sl, tp) = match (&spec, &last) {
            (Some(s), Some((t, _))) => {
                let e = if intent.side == Side::Buy { t.ask } else { t.bid };
                (e, s.round_price(e - sign * broker_sl_distance), s.round_price(e + sign * tp_distance))
            }
            _ => (0.0, 0.0, 0.0),
        };
        let proposal = TradeProposal {
            decision_id: decision_id.clone(),
            strategy_id: strategy_id.clone(),
            symbol: symbol.to_string(),
            side: intent.side,
            kind: OrderKind::Market,
            entry_price: 0.0,
            sl,
            tp,
            win_probability,
            probability_source,
            claimed_risk_amount: None,
            requested_volume,
            manual_launch: launch.as_ref().map(|l| l.launch_id.clone()),
            probability_gate: launch.as_ref().is_none_or(|l| l.probability_gate),
        };
        // Freshness is judged on the engine clock (receive time), not the broker clock.
        let fresh_tick = last.map(|(t, received)| Tick { ts_ms: received, ..t });
        let mut assessment = {
            let ctx = RiskContext {
                now_ms: now,
                mode: self.mode,
                connected: self.conn.is_some(),
                terminal,
                account: self.account.as_ref(),
                specs: &self.specs,
                tick: fresh_tick.as_ref(),
                positions: &self.positions,
                pending: &self.pending,
                day: self.accounting.as_ref().map(|a| &a.day),
                peak_equity: self.accounting.as_ref().map(|a| a.peak_equity).unwrap_or(0.0),
                live_armed: self.live_armed,
                recent_slippage_points: self.latency.median_slippage(symbol, 20),
            };
            self.risk.evaluate(&proposal, &ctx)
        };
        // ---- recovery & hedge: a second position is a new risk, never a martingale.
        let recovery = self.recovery_assessment(symbol, tf, intent.side, bar_ts, assessment.volume, assessment.risk_amount, now).await;
        checks.extend(recovery.checks.iter().cloned());
        // ---- micro-profit 2.0: feasibility of every configured net target for this trade.
        self.note_micro_targets(symbol, tf, intent.side, assessment.volume, entry, sl, now);
        let engine_ok = checks.iter().all(|c| c.passed);
        if !engine_ok {
            // An authorization minted while an engine-level check failed must not exist.
            assessment.authorization = None;
            assessment.approved = false;
        }
        let outcome = if !self.mode.can_execute() {
            "observed"
        } else if assessment.approved {
            "approved"
        } else {
            "rejected"
        };

        let mut dv = DecisionView {
            decision_id: decision_id.clone(),
            ts_ms: now,
            symbol: symbol.to_string(),
            timeframe: tf,
            strategy_id: strategy_id.clone(),
            side: intent.side,
            mode: self.mode,
            reason: intent.reason.clone(),
            evidence: intent.evidence.clone(),
            entry,
            sl,
            tp,
            outcome: outcome.to_string(),
            engine_checks: checks,
            assessment,
            cid: None,
        };

        // ---- persist the decision BEFORE anything is sent
        let record = DecisionRecord {
            decision_id: decision_id.clone(),
            ts_ms: now,
            symbol: symbol.to_string(),
            strategy_id: strategy_id.clone(),
            side: intent.side,
            mode: format!("{:?}", self.mode),
            signal: json!({ "timeframe": evidence_tf, "tick": tick.as_ref().map(|t| &t.decision), "bar": bar_ts, "reason": intent.reason, "evidence": intent.evidence, "regime": regime.as_str(), "entry": entry, "sl": sl, "tp": tp, "stop": stop_plan }),
            outcome: outcome.to_string(),
            verdict: Some(json!({ "engine_checks": dv.engine_checks, "risk": dv.assessment })),
        };
        // A decision that cannot be recorded can never lead to an order.
        let persisted = self.db_ok
            && match self.store.insert_decision(&record).await {
                Ok(()) => true,
                Err(e) => {
                    self.db_failed(&format!("décision: {e}"));
                    false
                }
            };

        if outcome == "approved" && persisted {
            let auth = dv.assessment.authorization.clone().expect("approved decisions carry an authorization");
            let point = spec.as_ref().map(|s| s.point).unwrap_or(0.0);
            match self.executor.submit_entry(&mut self.risk, &auth, point, now).await {
                Ok(body) => {
                    let cid = match &body {
                        aegis_protocol::Body::Order { cid, .. } => cid.clone(),
                        _ => String::new(),
                    };
                    let internal_us = started.elapsed().as_micros() as i64;
                    match self.send_order(body) {
                        Ok(()) => {
                            self.latency.on_sent(&cid, symbol, "open", Some(internal_us), now_ms());
                            let _ = self.executor.mark_sent(&cid).await;
                            self.inflight.insert(cid.clone(), symbol.to_string());
                            let terminal_kind = if terminal == Some(TerminalKind::Simulator) { "simulator" } else { "mt5" };
                            let mut seed = crate::intel::seed_journal(&decision_id, &cid, &strategy_id, symbol, tf, intent.side, regime.as_str(), terminal_kind, entry, sl, tp, dv.assessment.micro.as_ref());
                            seed.probability_raw = probability_raw;
                            seed.brain = brain_view.is_some();
                            seed.regime_detail = regime_detail.kind.as_str().to_string();
                            seed.entry_kind = if is_tick { "tick".to_string() } else { recovery.kind.as_str().to_string() };
                            seed.related_ticket = recovery.kind.related();
                            seed.stop_role = stop_plan.as_ref().map(|p| serde_json::to_value(p.role).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()).unwrap_or_default();
                            self.journal_seeds.insert(cid.clone(), seed);
                            let spread_cost = dv.assessment.micro.as_ref().map(|m| m.costs.spread).unwrap_or(0.0);
                            if let Some(acc) = self.accounting.as_mut() {
                                acc.day.on_entry_sent(spread_cost);
                                acc.day.on_risk_committed(auth.risk_amount);
                            }
                            self.persist_accounting().await;
                            self.log("info", "execution", format!(
                                "ordre {cid} envoyé: {} {} {} lot(s), SL {sl}, TP {tp} (décision {decision_id})",
                                intent.side, symbol, auth.volume
                            ));
                            self.permission_event("action", "engine", Some(&permission), format!("entrée {} {symbol} {} lot(s), ordre {cid}, décision {decision_id}", intent.side, auth.volume)).await;
                            if let Some(t) = &tick {
                                self.tick_note_entry(&cid, t, sl_distance, spec.as_ref().map(|s| s.point).unwrap_or(0.0));
                            }
                            dv.cid = Some(cid);
                        }
                        Err(why) => {
                            let _ = self.executor.mark_send_failed(&cid, &why).await;
                            self.log("warn", "execution", format!("ordre {cid} non envoyé: {why}"));
                            dv.outcome = "rejected".into();
                        }
                    }
                }
                Err(e) => {
                    self.log("warn", "execution", format!("décision {decision_id}: ordre refusé avant envoi: {e}"));
                    dv.outcome = "rejected".into();
                }
            }
        } else if outcome == "approved" {
            dv.outcome = "rejected".into();
        }

        if dv.assessment.checks.iter().any(|c| c.name == "taille_position" && !c.passed) {
            if let Some(spec) = spec.as_ref() {
                self.note_size_refusal(symbol, spec, entry, sl);
            }
        }
        let summary = match dv.outcome.as_str() {
            "approved" => "AUTORISÉ".to_string(),
            "observed" => format!("observé (MONITOR){}", if dv.failures().len() > 1 { format!(" — bloquerait: {}", dv.failures().into_iter().filter(|f| !f.starts_with("mode:")).collect::<Vec<_>>().join(" ; ")) } else { String::new() }),
            _ => format!("REJETÉ — {}", dv.failures().join(" ; ")),
        };
        self.log("info", "strategy", format!("signal {strategy_id} {} {symbol} {tf}: {} → {summary}", intent.side, intent.reason));
        let why = format!("{strategy_id}: {} → {summary}", intent.reason);
        self.note_entry_decision(symbol, tf, intent.side, &dv.outcome, why, &decision_id);
        if let Some(view) = brain_view {
            self.brain_record(view, &decision_id, dv.outcome == "approved");
        }
        let result = DecisionOutcome { decision_id: decision_id.clone(), outcome: dv.outcome.clone(), failures: dv.failures(), cid: dv.cid.clone() };
        if !is_tick {
            self.shadow_decision(&dv);
        }
        self.decisions.push_back(dv);
        while self.decisions.len() > 300 {
            self.decisions.pop_front();
        }
        self.cache.dirty = true;
        result
    }

    /// Close a position (fully or partially). Refused in MONITOR mode.
    pub(crate) async fn close_position(&mut self, p: &Position, volume: Option<f64>, reason: &str) -> Result<String, String> {
        if !self.mode.can_execute() {
            return Err("mode MONITOR: aucun ordre n'est envoyé".into());
        }
        let body = self.executor.submit_close(p, volume, reason, now_ms()).await.map_err(|e| e.to_string())?;
        self.dispatch_command(body, &format!("clôture de la position {}", p.ticket), reason).await
    }

    pub(crate) async fn dispatch_command(&mut self, body: aegis_protocol::Body, what: &str, reason: &str) -> Result<String, String> {
        let (cid, symbol, action, modify) = match &body {
            aegis_protocol::Body::Order { cid, symbol, action, ticket, sl, tp, .. } => (
                cid.clone(),
                symbol.clone(),
                format!("{action:?}").to_lowercase(),
                (*action == aegis_protocol::OrderAction::Modify).then_some((*ticket, *sl, *tp)),
            ),
            _ => (String::new(), String::new(), String::new(), None),
        };
        match self.send_order(body) {
            Ok(()) => {
                self.latency.on_sent(&cid, &symbol, &action, None, now_ms());
                if let Some((t, sl, tp)) = modify {
                    self.modify_requests.insert(cid.clone(), (t, sl, tp, false));
                    if self.modify_requests.len() > 500 {
                        self.modify_requests.clear();
                    }
                }
                let _ = self.executor.mark_sent(&cid).await;
                self.audit("execution", "command_sent", json!({ "cid": cid, "what": what, "reason": reason })).await;
                self.log("info", "execution", format!("{what} demandée ({reason})"));
                Ok(format!("{what} demandée"))
            }
            Err(why) => {
                let _ = self.executor.mark_send_failed(&cid, &why).await;
                Err(why)
            }
        }
    }

    // ---------------------------------------------------------- kill switch

    pub(crate) async fn engage_kill(&mut self, reason: &str, actor: &str) {
        let was_active = self.risk.kill_state().active;
        self.risk.engage_kill(reason, actor, now_ms());
        if was_active {
            return;
        }
        let state = self.risk.kill_state().clone();
        if let Err(e) = self.store.kv_set("kill_switch", &state).await {
            self.db_failed(&e.to_string());
        }
        self.audit(actor, "kill_switch_engaged", json!({ "reason": reason })).await;
        self.alert("critical", "risk", format!("ARRÊT D'URGENCE engagé par {actor}: {reason}"));
        self.log("error", "risk", format!("ARRÊT D'URGENCE engagé par {actor}: {reason} — nouvelles entrées bloquées"));
        self.kill_plan_pending = true;
        self.apply_kill_plan().await;
        self.studio_pause_all("arrêt d'urgence").await;
    }

    /// Apply the configured policy to AEGIS's own pending orders and positions.
    /// Positions opened outside AEGIS are never touched.
    pub(crate) async fn apply_kill_plan(&mut self) {
        let cfg = self.risk.config().clone();
        let close = cfg.kill_position_policy == aegis_risk::KillPositionPolicy::Close;
        let magic = self.cfg.execution.magic;
        let orders: Vec<PendingOrder> = if cfg.kill_cancel_pending { self.pending.iter().filter(|o| o.magic == magic).cloned().collect() } else { Vec::new() };
        let positions: Vec<Position> = if close { self.positions.iter().filter(|p| p.magic == magic).cloned().collect() } else { Vec::new() };
        if orders.is_empty() && positions.is_empty() {
            self.kill_plan_pending = false;
            if !close {
                let kept = self.positions.iter().filter(|p| p.magic == magic).count();
                if kept > 0 {
                    self.log("warn", "risk", format!("arrêt d'urgence: {kept} position(s) conservée(s) avec leurs SL/TP (politique « conserver »)"));
                }
            }
            return;
        }
        if !self.mode.can_execute() || self.conn.is_none() {
            self.log("warn", "risk", "arrêt d'urgence: annulations/clôtures en attente (mode MONITOR ou terminal déconnecté)".into());
            return;
        }
        self.kill_plan_pending = false;
        for o in orders {
            match self.executor.submit_cancel(&o, "arrêt d'urgence", now_ms()).await {
                Ok(body) => {
                    let _ = self.dispatch_command(body, &format!("annulation de l'ordre {}", o.ticket), "arrêt d'urgence").await;
                }
                Err(e) => self.log("warn", "risk", format!("annulation {} impossible: {e}", o.ticket)),
            }
        }
        for p in positions {
            if let Err(e) = self.close_position(&p, None, "arrêt d'urgence").await {
                self.log("warn", "risk", format!("clôture {} impossible: {e}", p.ticket));
            }
        }
    }
}
