//! Read-only Telegram bot: results of the running engine on a phone.
//!
//! - Answers `/status`, `/connection`, `/results`, `/positions`, `/history`, `/performance`,
//!   `/risk`, `/help` from the engine's real view. Nothing is invented: an unknown value is
//!   written "inconnu", and every answer from a simulator connection says so first.
//! - Only the Telegram user ids of `telegram.allowed_user_ids`, and only in a private chat
//!   (a group would expose the account to its members). Refusals are logged with the user id.
//! - No command trades, changes a limit, the mode or the emergency stop: the bot cannot act.
//! - Notifications (connection, positions, refused orders, protections, backtests, periodic
//!   report) go to the allowed users, rate-limited and de-duplicated.
//! - The token is read from the environment variable `ops.telegram_token_env`; it never
//!   appears in a log or an error message (HTTP errors are reduced to their kind).

use aegis_core::view::EngineView;
use aegis_core::{EngineConfig, EngineHandle};
use aegis_types::{format_ts, now_ms, Side, TerminalKind, TimestampMs};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotCommand {
    Status,
    Connection,
    Results,
    Positions,
    History,
    Performance,
    Risk,
    Help,
    Unknown(String),
}

/// `/results@MyBot extra` -> Results. `None` for a message that is not a command.
pub fn parse_command(text: &str) -> Option<BotCommand> {
    let first = text.split_whitespace().next()?;
    let name = first.strip_prefix('/')?;
    let name = name.split('@').next().unwrap_or("").to_lowercase();
    Some(match name.as_str() {
        "status" | "etat" => BotCommand::Status,
        "connection" | "connexion" => BotCommand::Connection,
        "results" | "resultats" => BotCommand::Results,
        "positions" => BotCommand::Positions,
        "history" | "historique" => BotCommand::History,
        "performance" => BotCommand::Performance,
        "risk" | "risque" => BotCommand::Risk,
        "help" | "aide" | "start" => BotCommand::Help,
        other => BotCommand::Unknown(other.chars().take(32).collect()),
    })
}

/// Only listed users, only in a private chat.
pub fn authorized(allowed: &[i64], user_id: i64, chat_type: &str) -> bool {
    chat_type == "private" && allowed.contains(&user_id)
}

pub const HELP: &str = "AEGIS — bot en lecture seule\n\
/status — état général\n\
/connection — MT5 : connexion, dernier tick, latence mesurée\n\
/results — résultats du jour (brut et net)\n\
/positions — positions ouvertes\n\
/history — dernières transactions clôturées\n\
/performance — net, drawdown, taux de réussite (jour, 7 j, 30 j, total)\n\
/risk — Risk Guardian : limites et blocages\n\
/help — cette aide\n\
Ce bot ne peut ni passer d'ordre, ni changer une limite, ni activer le mode réel.";

fn money(v: f64, cur: &str) -> String {
    format!("{v:+.2} {cur}")
}

fn opt_money(v: Option<f64>, cur: &str) -> String {
    v.map(|x| money(x, cur)).unwrap_or_else(|| "inconnu".into())
}

fn age(now: TimestampMs, t: TimestampMs) -> String {
    if t <= 0 {
        return "jamais".into();
    }
    let s = (now - t).max(0) / 1000;
    match s {
        0..=59 => format!("il y a {s} s"),
        60..=3599 => format!("il y a {} min", s / 60),
        _ => format!("il y a {} h {:02} min", s / 3600, (s % 3600) / 60),
    }
}

fn side(s: Side) -> &'static str {
    match s {
        Side::Buy => "BUY",
        Side::Sell => "SELL",
    }
}

/// Account number with all but the last 3 digits hidden.
pub fn mask_login(login: i64) -> String {
    let s = login.to_string();
    if s.len() <= 3 {
        return "***".into();
    }
    format!("***{}", &s[s.len() - 3..])
}

fn currency(v: &EngineView) -> String {
    v.account.as_ref().map(|a| a.currency.clone()).filter(|c| !c.is_empty()).unwrap_or_else(|| "(devise inconnue)".into())
}

fn header(v: &EngineView) -> String {
    let mut h = String::new();
    if v.is_simulator() {
        h.push_str("⚠ SIMULATEUR — données fictives, pas un broker\n");
    }
    h
}

/// The answer to one command, built only from the engine view.
pub fn answer(cmd: &BotCommand, v: &EngineView, now: TimestampMs) -> String {
    let cur = currency(v);
    let mut out = header(v);
    match cmd {
        BotCommand::Help => out.push_str(HELP),
        BotCommand::Unknown(c) => out.push_str(&format!("Commande inconnue « /{c} ».\n\n{HELP}")),
        BotCommand::Status => {
            out.push_str(&format!("AEGIS {} — mode {}\n", v.version, v.mode.label()));
            match &v.connection {
                Some(c) => out.push_str(&format!(
                    "Terminal : {} connecté ({}), compte {} {}, dernière réception {}\n",
                    if c.terminal == TerminalKind::Simulator { "SIMULATEUR" } else { "MT5" },
                    c.server,
                    mask_login(c.login),
                    c.trade_mode.as_str(),
                    age(now, c.last_rx_ms)
                )),
                None => out.push_str(&format!("Terminal : DÉCONNECTÉ ({})\n", if v.bridge.last_disconnect.is_empty() { "aucune connexion depuis le démarrage" } else { &v.bridge.last_disconnect })),
            }
            match &v.account {
                Some(a) => out.push_str(&format!("Solde {:.2} {cur}, fonds propres {:.2} {cur}\n", a.balance, a.equity)),
                None => out.push_str("Compte : inconnu (aucune donnée du terminal)\n"),
            }
            out.push_str(&format!("Positions ouvertes : {}, ordres en attente : {}\n", v.positions.len(), v.pending.len()));
            out.push_str(&format!("Résultat net du jour : {}\n", opt_money(v.daily_net, &cur)));
            if v.kill.active {
                out.push_str(&format!("ARRÊT D'URGENCE ACTIF : {}\n", v.kill.reason));
            }
            if let Some(h) = &v.daily_halt {
                out.push_str(&format!("Nouvelles entrées bloquées : {h}\n"));
            }
            let bad: Vec<String> = v.health.iter().filter(|m| m.status != aegis_core::view::HealthStatus::Ok && m.status != aegis_core::view::HealthStatus::Inactive).map(|m| format!("{} ({})", m.name, m.detail)).collect();
            if !bad.is_empty() {
                out.push_str(&format!("Modules à surveiller : {}\n", bad.join(" ; ")));
            }
        }
        BotCommand::Connection => match &v.connection {
            None => {
                out.push_str("MT5 : DÉCONNECTÉ — les nouvelles entrées sont bloquées.\n");
                if !v.bridge.last_disconnect.is_empty() {
                    out.push_str(&format!("Dernière déconnexion : {}\n", v.bridge.last_disconnect));
                }
                if !v.bridge.last_refusal.is_empty() {
                    out.push_str(&format!("Dernier refus : {}\n", v.bridge.last_refusal));
                }
                out.push_str(&format!("Connexions acceptées depuis le démarrage : {}\n", v.bridge.connections_accepted));
            }
            Some(c) => {
                out.push_str(&format!(
                    "{} connecté depuis {} — {} {}\nDernière réception {} ; trames reçues {}, envoyées {}\n",
                    if c.terminal == TerminalKind::Simulator { "SIMULATEUR" } else { "MT5" },
                    format_ts(c.connected_ms),
                    c.server,
                    mask_login(c.login),
                    age(now, c.last_rx_ms),
                    c.frames_in,
                    c.frames_out
                ));
                let l = &c.link;
                if l.supported {
                    out.push_str(&format!(
                        "Aller-retour AEGIS↔MT5 (local, hors broker) : dernier {:.1} ms, moyenne {:.1} ms, p95 {:.1} ms ({} mesures, {} perdues)\n",
                        l.last_ms.unwrap_or(f64::NAN),
                        l.avg_ms.unwrap_or(f64::NAN),
                        l.p95_ms.unwrap_or(f64::NAN),
                        l.samples,
                        l.lost
                    ));
                } else {
                    out.push_str("Aller-retour AEGIS↔MT5 : non mesuré (connecteur antérieur à 1.32 ou pas encore de réponse)\n");
                }
                let q = &v.guardian.execution.roundtrip_ms;
                match q.p50 {
                    Some(p50) => out.push_str(&format!("Ordres (envoi → réponse du broker) : médiane {p50:.0} ms sur {} ordres\n", q.count)),
                    None => out.push_str("Ordres : aucune exécution mesurée\n"),
                }
            }
        },
        BotCommand::Results => {
            out.push_str("Résultats du jour (jour comptable du moteur, UTC)\n");
            match &v.day {
                None => out.push_str("Aucune donnée de compte pour aujourd'hui.\n"),
                Some(d) => {
                    let net = d.realized_gross + d.commissions + d.swaps + d.fees;
                    out.push_str(&format!(
                        "Transactions clôturées : {} (gagnantes {})\nBrut réalisé : {}\nCommissions {:.2}, swaps {:.2}, frais {:.2} {cur}\nNet réalisé (après commissions, swaps, frais) : {}\nSpread estimé payé : {:.2} {cur}, glissement mesuré : {:.2} {cur}\n",
                        d.closed_trades,
                        d.winning_trades,
                        money(d.realized_gross, &cur),
                        d.commissions,
                        d.swaps,
                        d.fees,
                        money(net, &cur),
                        d.spread_cost_est,
                        d.slippage_cost
                    ));
                }
            }
            out.push_str(&format!("Flottant des positions ouvertes : {}\n", opt_money(v.floating_pnl, &cur)));
            out.push_str(&format!("Net du jour (fonds propres) : {}{}\n", opt_money(v.daily_net, &cur), v.daily_net_pct.map(|p| format!(" ({p:+.2} %)")).unwrap_or_default()));
        }
        BotCommand::Positions => {
            if v.positions.is_empty() {
                out.push_str("Aucune position ouverte.\n");
            }
            for p in v.positions.iter().take(20) {
                out.push_str(&format!(
                    "#{} {} {} {:.2} lot @ {} — TP {} — flottant {} — ouverte {}{}\n",
                    p.ticket,
                    p.symbol,
                    side(p.side),
                    p.volume,
                    p.price_open,
                    if p.tp > 0.0 { p.tp.to_string() } else { "aucun".into() },
                    money(p.floating(), &cur),
                    format_ts(p.open_ts),
                    if v.foreign_tickets.contains(&p.ticket) { " (pas ouverte par AEGIS)" } else { "" }
                ));
            }
            if v.positions.len() > 20 {
                out.push_str(&format!("… et {} autres\n", v.positions.len() - 20));
            }
            if !v.pending.is_empty() {
                out.push_str(&format!("Ordres en attente : {}\n", v.pending.len()));
            }
        }
        BotCommand::History => {
            if v.deals.is_empty() {
                out.push_str("Aucune transaction clôturée connue.\n");
            }
            for d in v.deals.iter().take(10) {
                out.push_str(&format!("{} {} {} {:.2} lot — brut {} — net {}\n", format_ts(d.ts_ms), d.symbol, side(d.side), d.volume, money(d.profit, &cur), money(d.net(), &cur)));
            }
        }
        BotCommand::Performance => {
            let p = &v.performance;
            for (label, s) in [("Aujourd'hui", &p.today), ("7 jours", &p.last_7_days), ("30 jours", &p.last_30_days), ("Total", &p.all_time)] {
                if s.trades == 0 {
                    out.push_str(&format!("{label} : aucune transaction\n"));
                    continue;
                }
                out.push_str(&format!(
                    "{label} : {} trades, net {}, brut {}, coûts {:.2} {cur}, réussite {}, net moyen {}\n",
                    s.trades,
                    money(s.net, &cur),
                    money(s.gross, &cur),
                    s.avg_cost.map(|c| c * s.trades as f64).unwrap_or(0.0),
                    s.win_rate.map(|w| format!("{:.0} %", w * 100.0)).unwrap_or_else(|| "inconnu".into()),
                    opt_money(s.expectancy, &cur)
                ));
            }
            out.push_str(&format!("Drawdown max (net cumulé) : {:.2} {cur}\n", p.max_drawdown));
            out.push_str(&format!("Drawdown des fonds propres : {}\n", v.drawdown_pct.map(|d| format!("{d:.2} %")).unwrap_or_else(|| "inconnu".into())));
            out.push_str("Le passé ne garantit pas les résultats futurs.\n");
        }
        BotCommand::Risk => {
            let r = &v.risk_config;
            out.push_str(&format!("Risk Guardian — mode {}\n", v.mode.label()));
            out.push_str(&format!("Arrêt d'urgence : {}\n", if v.kill.active { format!("ACTIF ({})", v.kill.reason) } else { "inactif".into() }));
            out.push_str(&format!("Entrées bloquées pour la journée : {}\n", v.daily_halt.clone().unwrap_or_else(|| "non".into())));
            out.push_str(&format!(
                "Perte journalière max {:.2} %, drawdown max {:.2} %, risque/trade {:.2} %\nVolume max {} lot, positions max {} ({} par symbole), trades/jour max {}\nSpread max {} points, données périmées après {} s\n",
                r.max_daily_loss_pct,
                r.max_drawdown_pct,
                r.risk_per_trade_pct,
                if r.max_lots_per_trade > 0.0 { r.max_lots_per_trade.to_string() } else { "selon le risque".into() },
                r.max_open_positions,
                r.max_positions_per_symbol,
                r.max_trades_per_day,
                r.max_spread_points,
                r.max_tick_age_ms / 1000
            ));
            if !v.guardian.unprotected_tickets.is_empty() {
                out.push_str(&format!("Positions sans stop d'urgence chez le broker : {:?}\n", v.guardian.unprotected_tickets));
            }
            out.push_str("Une limite journalière ne garantit pas une perte maximale exacte (glissement, gaps, coupures).\n");
            out.push_str("Ce bot ne peut pas modifier ces limites.\n");
        }
    }
    out
}

// ------------------------------------------------------------------ notifications

/// What the previous view looked like, to report only changes.
#[derive(Default)]
pub struct Notifier {
    primed: bool,
    connected: Option<bool>,
    positions: BTreeMap<i64, String>,
    orders_seen: std::collections::HashSet<String>,
    kill: bool,
    halt: Option<String>,
    backtest: Option<String>,
    last_report_ms: TimestampMs,
}

impl Notifier {
    /// Messages for what changed since the previous call. The first call only records the state.
    pub fn events(&mut self, v: &EngineView, now: TimestampMs, notify: &[String], report_every_min: u32) -> Vec<String> {
        let on = |k: &str| notify.iter().any(|n| n == k);
        let mut out = Vec::new();
        let cur = currency(v);
        let tag = if v.is_simulator() { "[SIMULATEUR] " } else { "" };

        let connected = v.connection.is_some();
        if self.primed && on("connection") && self.connected != Some(connected) {
            out.push(if connected {
                format!("{tag}✅ MT5 connecté ({})", v.connection.as_ref().map(|c| c.server.as_str()).unwrap_or(""))
            } else {
                format!("❌ MT5 déconnecté : {} — nouvelles entrées bloquées", if v.bridge.last_disconnect.is_empty() { "raison inconnue" } else { &v.bridge.last_disconnect })
            });
        }
        self.connected = Some(connected);

        // Positions are compared only while connected: a disconnection is not a closure.
        if connected {
            let now_pos: BTreeMap<i64, String> = v.positions.iter().map(|p| (p.ticket, format!("{} {} {:.2} lot @ {}", p.symbol, side(p.side), p.volume, p.price_open))).collect();
            if self.primed && on("positions") {
                for (t, d) in &now_pos {
                    if !self.positions.contains_key(t) {
                        out.push(format!("{tag}📈 Position ouverte #{t} : {d}"));
                    }
                }
                for (t, d) in &self.positions {
                    if !now_pos.contains_key(t) {
                        let net: f64 = v.deals.iter().filter(|x| x.position_ticket == *t).map(|x| x.net()).sum();
                        let known = v.deals.iter().any(|x| x.position_ticket == *t);
                        out.push(format!("{tag}📉 Position clôturée #{t} : {d} — net {}", if known { money(net, &cur) } else { "pas encore reçu du broker".into() }));
                    }
                }
            }
            self.positions = now_pos;
        }

        for o in &v.orders {
            let bad = matches!(o.status.as_str(), "rejected" | "failed" | "not_executed" | "unknown");
            let key = format!("{}:{}", o.cid, o.status);
            if bad && !self.orders_seen.contains(&key) {
                if self.primed && on("orders") {
                    out.push(format!(
                        "{tag}⚠ Ordre {} {} {} : {}{}",
                        o.symbol,
                        side(o.side),
                        o.status,
                        o.message.clone().unwrap_or_default(),
                        o.retcode.map(|r| format!(" (code {r})")).unwrap_or_default()
                    ));
                }
                self.orders_seen.insert(key);
            }
        }
        if self.orders_seen.len() > 5_000 {
            self.orders_seen.clear(); // bounded memory; older orders are no longer in the view anyway
            for o in &v.orders {
                self.orders_seen.insert(format!("{}:{}", o.cid, o.status));
            }
        }

        if self.primed && on("protections") {
            if v.kill.active && !self.kill {
                out.push(format!("🛑 ARRÊT D'URGENCE : {}", v.kill.reason));
            }
            if v.daily_halt.is_some() && v.daily_halt != self.halt {
                out.push(format!("⛔ Nouvelles entrées bloquées : {}", v.daily_halt.clone().unwrap_or_default()));
            }
        }
        self.kill = v.kill.active;
        self.halt = v.daily_halt.clone();

        let bt = v.last_backtest.as_ref().map(|b| b.run.run_id.clone());
        if self.primed && on("backtests") && bt.is_some() && bt != self.backtest {
            if let Some(b) = &v.last_backtest {
                out.push(format!(
                    "🧪 Backtest terminé : {} {} {} ({}) — {} trades, net {:.2}",
                    b.run.strategy_id,
                    b.run.symbol,
                    b.run.timeframe,
                    b.run.origin.as_str(),
                    b.full.trades,
                    b.full.net_profit
                ));
            }
        }
        self.backtest = bt;

        if on("report") && report_every_min > 0 {
            let every = report_every_min as i64 * 60_000;
            if self.last_report_ms == 0 {
                self.last_report_ms = now;
            } else if now - self.last_report_ms >= every {
                self.last_report_ms = now;
                out.push(format!("🗒 Rapport périodique\n{}", answer(&BotCommand::Results, v, now)));
            }
        }
        self.primed = true;
        out
    }
}

/// At most `per_minute` messages per rolling minute; the same text is sent once per 10 minutes.
pub struct RateLimiter {
    per_minute: usize,
    sent: VecDeque<TimestampMs>,
    recent_texts: VecDeque<(TimestampMs, String)>,
    pub dropped: u64,
}

impl RateLimiter {
    pub fn new(per_minute: u32) -> Self {
        RateLimiter { per_minute: per_minute.max(1) as usize, sent: VecDeque::new(), recent_texts: VecDeque::new(), dropped: 0 }
    }

    pub fn allow(&mut self, text: &str, now: TimestampMs) -> bool {
        while self.sent.front().is_some_and(|t| now - t >= 60_000) {
            self.sent.pop_front();
        }
        while self.recent_texts.front().is_some_and(|(t, _)| now - t >= 600_000) {
            self.recent_texts.pop_front();
        }
        if self.recent_texts.iter().any(|(_, t)| t == text) || self.sent.len() >= self.per_minute {
            self.dropped += 1;
            return false;
        }
        self.sent.push_back(now);
        self.recent_texts.push_back((now, text.to_string()));
        true
    }
}

// ------------------------------------------------------------------ transport

const API: &str = "https://api.telegram.org";

/// Never returns the URL (it contains the token).
fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, _) => format!("HTTP {code}"),
        ureq::Error::Transport(t) => format!("transport {:?}", t.kind()),
    }
}

struct Api {
    agent: ureq::Agent,
    token: String,
}

impl Api {
    fn call(&self, method: &str, body: Value, timeout: Duration) -> Result<Value, String> {
        let r = self.agent.post(&format!("{API}/bot{}/{method}", self.token)).timeout(timeout).send_json(body).map_err(http_error)?;
        let v: Value = r.into_json().map_err(|e| format!("réponse illisible ({})", e.kind()))?;
        if v["ok"].as_bool() != Some(true) {
            return Err(format!("refus de Telegram: {}", v["description"].as_str().unwrap_or("?").chars().take(120).collect::<String>()));
        }
        Ok(v["result"].clone())
    }

    fn send(&self, chat: i64, text: &str) -> Result<(), String> {
        let text: String = text.chars().take(4000).collect();
        self.call("sendMessage", json!({ "chat_id": chat, "text": text, "disable_web_page_preview": true }), Duration::from_secs(15)).map(|_| ())
    }
}

/// What the API shows about the bot (no token, no user id).
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct BotStatus {
    pub enabled: bool,
    pub running: bool,
    pub bot_username: Option<String>,
    pub allowed_users: usize,
    pub notify: Vec<String>,
    pub commands_answered: u64,
    pub refused: u64,
    pub notifications_sent: u64,
    pub notifications_dropped: u64,
    pub last_command_ms: Option<TimestampMs>,
    pub last_error: Option<String>,
}

pub type SharedStatus = Arc<std::sync::Mutex<BotStatus>>;

fn update(st: &SharedStatus, f: impl FnOnce(&mut BotStatus)) {
    let mut g = st.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g);
}

pub struct TelegramHandle {
    stop: Arc<AtomicBool>,
    pub status: SharedStatus,
}

impl TelegramHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Start the bot threads if `telegram.bot_enabled`. A missing token disables the bot with an
/// error in the log; it never stops the engine.
pub fn spawn(engine: Arc<EngineHandle>, cfg: &EngineConfig, status: SharedStatus) -> Option<TelegramHandle> {
    let tc = cfg.telegram.clone();
    update(&status, |s| {
        s.enabled = tc.bot_enabled;
        s.allowed_users = tc.allowed_user_ids.len();
        s.notify = tc.notify.clone();
    });
    if !tc.bot_enabled {
        return None;
    }
    let token = match std::env::var(&cfg.ops.telegram_token_env) {
        Ok(t) if !t.trim().is_empty() => t.trim().to_string(),
        _ => {
            tracing::error!("telegram: bot activé mais la variable {} est absente : bot non démarré", cfg.ops.telegram_token_env);
            update(&status, |s| s.last_error = Some(format!("variable d'environnement {} absente : bot non démarré", cfg.ops.telegram_token_env)));
            return None;
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).build();
    let api = Arc::new(Api { agent, token });

    match api.call("getMe", json!({}), Duration::from_secs(15)) {
        Ok(me) => {
            tracing::info!("telegram: bot @{} prêt, {} utilisateur(s) autorisé(s)", me["username"].as_str().unwrap_or("?"), tc.allowed_user_ids.len());
            update(&status, |s| s.bot_username = me["username"].as_str().map(str::to_string));
        }
        Err(e) => {
            tracing::error!("telegram: vérification du bot impossible ({e}) ; nouvelles tentatives en arrière-plan");
            update(&status, |s| s.last_error = Some(format!("vérification du bot impossible ({e})")));
        }
    }
    update(&status, |s| s.running = true);

    // Commands: long polling.
    {
        let (api, engine, stop, tc, status) = (api.clone(), engine.clone(), stop.clone(), tc.clone(), status.clone());
        std::thread::Builder::new()
            .name("aegis-telegram-poll".into())
            .spawn(move || {
                let mut offset: i64 = 0;
                let mut backoff = 1u64;
                while !stop.load(Ordering::SeqCst) {
                    let updates = api.call("getUpdates", json!({ "offset": offset, "timeout": tc.poll_timeout_s, "allowed_updates": ["message"] }), Duration::from_secs(tc.poll_timeout_s + 10));
                    let list = match updates {
                        Ok(Value::Array(a)) => {
                            if backoff > 1 {
                                update(&status, |s| s.last_error = None);
                            }
                            backoff = 1;
                            a
                        }
                        Ok(_) => Vec::new(),
                        Err(e) => {
                            tracing::warn!("telegram: lecture des messages impossible ({e}), nouvel essai dans {backoff} s");
                            update(&status, |s| s.last_error = Some(format!("lecture des messages impossible ({e})")));
                            std::thread::sleep(Duration::from_secs(backoff));
                            backoff = (backoff * 2).min(60);
                            continue;
                        }
                    };
                    for u in list {
                        offset = offset.max(u["update_id"].as_i64().unwrap_or(0) + 1);
                        let m = &u["message"];
                        let (Some(user), Some(chat)) = (m["from"]["id"].as_i64(), m["chat"]["id"].as_i64()) else { continue };
                        let Some(cmd) = m["text"].as_str().and_then(parse_command) else { continue };
                        let chat_type = m["chat"]["type"].as_str().unwrap_or("");
                        if !authorized(&tc.allowed_user_ids, user, chat_type) {
                            tracing::warn!("telegram: accès refusé à l'utilisateur {user} (discussion {chat_type})");
                            update(&status, |s| s.refused += 1);
                            if chat_type == "private" {
                                let _ = api.send(chat, "Accès refusé. Votre identifiant Telegram n'est pas autorisé sur ce moteur AEGIS.");
                            }
                            continue;
                        }
                        tracing::info!("telegram: commande {:?} de l'utilisateur {user}", cmd);
                        let text = answer(&cmd, &engine.snapshot(), now_ms());
                        match api.send(chat, &text) {
                            Ok(()) => update(&status, |s| {
                                s.commands_answered += 1;
                                s.last_command_ms = Some(now_ms());
                            }),
                            Err(e) => {
                                tracing::warn!("telegram: réponse non envoyée ({e})");
                                update(&status, |s| s.last_error = Some(format!("réponse non envoyée ({e})")));
                            }
                        }
                    }
                }
            })
            .ok()?;
    }

    // Notifications.
    if !tc.notify.is_empty() {
        let (api, engine, stop, status) = (api, engine, stop.clone(), status.clone());
        std::thread::Builder::new()
            .name("aegis-telegram-notify".into())
            .spawn(move || {
                let mut n = Notifier::default();
                let mut rl = RateLimiter::new(tc.max_notifications_per_minute);
                while !stop.load(Ordering::SeqCst) {
                    let now = now_ms();
                    for text in n.events(&engine.snapshot(), now, &tc.notify, tc.report_interval_min) {
                        if !rl.allow(&text, now) {
                            tracing::info!("telegram: notification non envoyée (limite de fréquence ou doublon)");
                            update(&status, |s| s.notifications_dropped += 1);
                            continue;
                        }
                        for user in &tc.allowed_user_ids {
                            match api.send(*user, &text) {
                                Ok(()) => update(&status, |s| s.notifications_sent += 1),
                                Err(e) => {
                                    tracing::warn!("telegram: notification non envoyée ({e})");
                                    update(&status, |s| s.last_error = Some(format!("notification non envoyée ({e})")));
                                }
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
            })
            .ok()?;
    }
    Some(TelegramHandle { stop, status })
}
