//! MCP server (`aegisd mcp`): lets AI assistants (any MCP client: Claude, GPT-based clients,
//! others) work with a RUNNING AEGIS engine through a fixed set of controlled tools.
//!
//! - Transport: JSON-RPC 2.0 over stdio, one message per line (MCP "stdio" transport).
//!   stdout carries only protocol messages; diagnostics go to stderr.
//! - The server talks to the engine through its authenticated control API (token + pinned
//!   TLS), like AEGIS Desktop. The model never touches the database, the orders or a secret:
//!   every request becomes an engine command that the engine validates, and the Risk Guardian
//!   decides as for any other request.
//! - Permissions are chosen when the server starts (`--permissions`): `read` (state, market,
//!   positions, history, risk), `analysis` (signal explanations, strategies), `candidates`
//!   (save a new strategy version, never launched), `backtest` (candle backtests, Quick Lab),
//!   `demo` (launch / stop a strategy on a DEMO account). `real` is refused in this version:
//!   no tool can trade on a real account, change a risk limit or switch the mode.
//! - Every call is journaled (`<data_dir>/logs/mcp-audit.jsonl`): time, tool, arguments,
//!   decision (allowed / refused) and outcome.

use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{BufRead, Write};

pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Permission {
    Read,
    Analysis,
    Candidates,
    Backtest,
    Demo,
}

impl Permission {
    pub fn parse(s: &str) -> Result<Permission, String> {
        Ok(match s.trim() {
            "read" => Permission::Read,
            "analysis" => Permission::Analysis,
            "candidates" => Permission::Candidates,
            "backtest" => Permission::Backtest,
            "demo" => Permission::Demo,
            "real" | "live" => return Err("la permission `real` n'existe pas dans cette version : aucun outil MCP ne peut agir sur un compte réel".into()),
            other => return Err(format!("permission inconnue `{other}` (read, analysis, candidates, backtest, demo)")),
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Permission::Read => "read",
            Permission::Analysis => "analysis",
            Permission::Candidates => "candidates",
            Permission::Backtest => "backtest",
            Permission::Demo => "demo",
        }
    }
}

pub fn parse_permissions(s: &str) -> Result<BTreeSet<Permission>, String> {
    let set: BTreeSet<Permission> = s.split(',').filter(|x| !x.trim().is_empty()).map(Permission::parse).collect::<Result<_, _>>()?;
    if set.is_empty() {
        return Err("au moins une permission".into());
    }
    Ok(set)
}

/// What the MCP server needs from the engine (the control API in production).
pub trait Backend {
    fn get(&self, path: &str) -> Result<Value, String>;
    fn command(&self, cmd: Value) -> Result<String, String>;
}

impl Backend for aegis_client::Client {
    fn get(&self, path: &str) -> Result<Value, String> {
        aegis_client::Client::get(self, path).map_err(|e| e.to_string())
    }
    fn command(&self, cmd: Value) -> Result<String, String> {
        aegis_client::Client::command(self, &cmd).map_err(|e| e.to_string())
    }
}

struct Tool {
    name: &'static str,
    permission: Permission,
    description: &'static str,
    schema: fn() -> Value,
}

fn no_args() -> Value {
    json!({ "type": "object", "properties": {}, "additionalProperties": false })
}

fn tools() -> Vec<Tool> {
    vec![
        Tool { name: "aegis_status", permission: Permission::Read, description: "État général d'AEGIS : version, mode (MONITOR/DEMO/LIVE), terminal, compte (devise, solde, fonds propres), positions, résultat net du jour, arrêt d'urgence, santé des modules. Données réelles du moteur ; « simulator » signale des données fictives.", schema: no_args },
        Tool { name: "aegis_connection", permission: Permission::Read, description: "Connexion MT5 : terminal, dernière réception, trames, aller-retour local AEGIS↔MT5 mesuré (ms), latences des ordres, refus et dernière déconnexion.", schema: no_args },
        Tool { name: "aegis_market", permission: Permission::Read, description: "Marché : pour chaque instrument, Bid, Ask, spread (points), âge du dernier tick, problèmes de qualité des données, dernière décision tick (BUY/SELL/WAIT) et ses raisons.", schema: no_args },
        Tool { name: "aegis_positions", permission: Permission::Read, description: "Positions ouvertes et ordres en attente, tels que rapportés par le terminal.", schema: no_args },
        Tool { name: "aegis_history", permission: Permission::Read, description: "Dernières transactions clôturées (brut, commissions, swap, frais, net) et derniers ordres avec leur statut réel.", schema: || json!({ "type": "object", "properties": { "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 20 } }, "additionalProperties": false }) },
        Tool { name: "aegis_risk", permission: Permission::Read, description: "Risk Guardian : limites en vigueur, arrêt d'urgence, blocage du jour, positions non protégées, risque du portefeuille. Lecture seule.", schema: no_args },
        Tool { name: "aegis_performance", permission: Permission::Read, description: "Performance des transactions fermées : jour, 7 j, 30 j, total (net, brut, coûts, taux de réussite, espérance, drawdown).", schema: no_args },
        Tool { name: "aegis_explain_signals", permission: Permission::Analysis, description: "Explication des derniers signaux : stratégie, sens, raisons, preuves chiffrées, contrôles refusés par le moteur ou le Risk Guardian.", schema: || json!({ "type": "object", "properties": { "symbol": { "type": "string" }, "limit": { "type": "integer", "minimum": 1, "maximum": 50, "default": 10 } }, "additionalProperties": false }) },
        Tool { name: "aegis_strategies", permission: Permission::Analysis, description: "Stratégies du Strategy Studio (dont BASE M1/M2 COULEUR) : identifiant, version, paramètres, lancements en cours, résultats FORWARD.", schema: no_args },
        Tool { name: "aegis_create_candidate", permission: Permission::Candidates, description: "Enregistre un CANDIDAT (Challenger) : une nouvelle stratégie dérivée d'une stratégie nommée (`base`, ex. m1m2_color) avec des paramètres. Elle est versionnée et n'est PAS lancée.", schema: || json!({ "type": "object", "properties": { "base": { "type": "string" }, "name": { "type": "string" }, "params": { "type": "object" }, "note": { "type": "string" } }, "required": ["base", "params"], "additionalProperties": false }) },
        Tool { name: "aegis_run_backtest", permission: Permission::Backtest, description: "Backtest sur bougies stockées (walk-forward) d'une stratégie bougies. Décrit le passé sous hypothèses ; ce n'est pas une prédiction.", schema: || json!({ "type": "object", "properties": { "strategy_id": { "type": "string" }, "symbol": { "type": "string" }, "timeframe": { "type": "string", "enum": ["M1", "M5", "M15", "M30", "H1"] }, "origin": { "type": "string", "enum": ["broker", "synthetic"], "default": "broker" } }, "required": ["strategy_id", "symbol", "timeframe"], "additionalProperties": false }) },
        Tool { name: "aegis_quick_lab", permission: Permission::Backtest, description: "Quick Lab : vérifie une stratégie et la rejoue sur les ticks archivés (coûts inclus).", schema: || json!({ "type": "object", "properties": { "id": { "type": "string" }, "symbol": { "type": "string" }, "hours": { "type": "integer", "minimum": 0, "maximum": 720, "default": 24 }, "data_origin": { "type": "string", "enum": ["broker", "synthetic"], "default": "broker" } }, "required": ["id", "symbol"], "additionalProperties": false }) },
        Tool { name: "aegis_results", permission: Permission::Backtest, description: "Résultats du dernier backtest et du dernier Quick Lab.", schema: no_args },
        Tool { name: "aegis_launch_demo", permission: Permission::Demo, description: "Lance une stratégie en DÉMO (compte de démonstration uniquement ; refusé sur un compte réel). Exige confirm = \"DEMO\". Le Risk Guardian, les limites et l'arrêt d'urgence s'appliquent.", schema: || json!({ "type": "object", "properties": { "id": { "type": "string" }, "symbols": { "type": "array", "items": { "type": "string" }, "minItems": 1 }, "confirm": { "type": "string" }, "note": { "type": "string" } }, "required": ["id", "symbols", "confirm"], "additionalProperties": false }) },
        Tool { name: "aegis_stop_launch", permission: Permission::Demo, description: "Arrête un lancement (les positions ouvertes restent gérées).", schema: || json!({ "type": "object", "properties": { "launch_id": { "type": "string" }, "reason": { "type": "string" } }, "required": ["launch_id"], "additionalProperties": false }) },
    ]
}

pub struct McpServer<B: Backend> {
    backend: B,
    perms: BTreeSet<Permission>,
    audit: Option<std::fs::File>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

fn pick(v: &Value, keys: &[&str]) -> Value {
    Value::Object(keys.iter().map(|k| (k.to_string(), v.get(*k).cloned().unwrap_or(Value::Null))).collect())
}

impl<B: Backend> McpServer<B> {
    pub fn new(backend: B, perms: BTreeSet<Permission>, audit: Option<std::fs::File>) -> Self {
        McpServer { backend, perms, audit }
    }

    fn journal(&mut self, entry: Value) {
        if let Some(f) = self.audit.as_mut() {
            let _ = writeln!(f, "{entry}");
        }
    }

    fn summary(&self) -> Result<Value, String> {
        self.backend.get("/api/v1/summary")
    }

    fn section(&self, name: &str) -> Result<Value, String> {
        self.backend.get(&format!("/api/v1/view/{name}"))
    }

    /// Run one tool. Errors are returned as text for the model (MCP `isError`).
    fn run(&mut self, name: &str, a: &Value) -> Result<Value, String> {
        Ok(match name {
            "aegis_status" => {
                let v = self.summary()?;
                let mut out = pick(&v, &["version", "mode", "live_armed", "account", "daily_net", "daily_net_pct", "floating_pnl", "drawdown_pct", "kill", "daily_halt", "health", "alerts"]);
                out["terminal"] = v["connection"].get("terminal").cloned().unwrap_or(json!("disconnected"));
                out["simulator"] = json!(v["connection"]["terminal"] == "simulator");
                out["open_positions"] = json!(v["positions"].as_array().map(Vec::len).unwrap_or(0));
                out
            }
            "aegis_connection" => {
                let v = self.summary()?;
                let g = self.section("guardian")?;
                let mut c = v["connection"].clone();
                if let Some(o) = c.as_object_mut() {
                    o.remove("login"); // the account number is not needed by a model
                }
                json!({ "connection": c, "bridge": v["bridge"], "order_latency": g["execution"]["roundtrip_ms"], "broker_ms": g["execution"]["broker_ms"], "network_ms": g["execution"]["network_ms"], "note": "link = aller-retour local AEGIS↔MT5 (hors broker) ; order_latency = envoi d'ordre → réponse du broker" })
            }
            "aegis_market" => {
                let v = self.summary()?;
                let markets: Vec<Value> = v["markets"].as_array().cloned().unwrap_or_default().iter().map(|m| json!({ "symbol": m["symbol"], "tick": m["tick"], "received_ms": m["received_ms"], "spread_points": m["spread_points"], "issues": m["issues"], "ticks_received": m["ticks_received"] })).collect();
                json!({ "now_ms": v["now_ms"], "markets": markets, "tick_decisions": v["tick_brief"]["symbols"] })
            }
            "aegis_positions" => {
                let v = self.summary()?;
                json!({ "positions": v["positions"], "pending": v["pending"], "foreign_tickets": v["foreign_tickets"], "currency": v["account"]["currency"] })
            }
            "aegis_history" => {
                let n = a["limit"].as_u64().unwrap_or(20).clamp(1, 200) as usize;
                let deals = self.section("deals")?;
                let orders = self.section("orders")?;
                let take = |x: &Value| Value::Array(x.as_array().map(|a| a.iter().take(n).cloned().collect()).unwrap_or_default());
                json!({ "deals": take(&deals), "orders": take(&orders) })
            }
            "aegis_risk" => {
                let v = self.summary()?;
                let g = self.section("guardian")?;
                json!({ "risk_config": v["risk_config"], "kill": v["kill"], "daily_halt": v["daily_halt"], "mode": v["mode"], "unprotected_tickets": g["unprotected_tickets"], "portfolio_risk_pct": g["portfolio_risk_pct"], "portfolio_risk_limit_pct": g["portfolio_risk_limit_pct"], "note": "lecture seule : aucun outil MCP ne modifie ces limites" })
            }
            "aegis_performance" => {
                let p = self.section("performance")?;
                json!({ "today": p["today"], "last_7_days": p["last_7_days"], "last_30_days": p["last_30_days"], "all_time": p["all_time"], "max_drawdown": p["max_drawdown"], "note": "résultats passés des transactions fermées ; aucune garantie pour l'avenir" })
            }
            "aegis_explain_signals" => {
                let n = a["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
                let sym = s(a, "symbol");
                let studio = self.section("studio")?;
                let decisions = self.section("decisions")?;
                let keep = |x: &Value| sym.as_ref().is_none_or(|s| x["symbol"].as_str() == Some(s.as_str()));
                let sig: Vec<Value> = studio["signals"].as_array().cloned().unwrap_or_default().into_iter().filter(keep).take(n).collect();
                let dec: Vec<Value> = decisions.as_array().cloned().unwrap_or_default().into_iter().filter(keep).take(n).map(|d| pick(&d, &["ts_ms", "symbol", "strategy_id", "side", "reason", "evidence", "outcome", "engine_checks"])).collect();
                json!({ "studio_signals": sig, "decisions": dec, "note": "une force de signal n'est pas une probabilité" })
            }
            "aegis_strategies" => {
                let st = self.section("studio")?;
                json!({ "definitions": st["definitions"], "launches": st["launches"], "forward": st["forward"] })
            }
            "aegis_create_candidate" => {
                let base = s(a, "base").ok_or("`base` manquant")?;
                let params = a.get("params").cloned().filter(Value::is_object).ok_or("`params` doit être un objet")?;
                let msg = self.backend.command(json!({ "type": "strategy_save", "args": { "id": null, "name": s(a, "name"), "base": base, "params": params, "note": format!("[MCP] {}", s(a, "note").unwrap_or_default()) } }))?;
                json!({ "message": msg, "launched": false })
            }
            "aegis_run_backtest" => {
                let msg = self.backend.command(json!({ "type": "run_backtest", "args": { "strategy_id": s(a, "strategy_id"), "symbol": s(a, "symbol"), "timeframe": s(a, "timeframe"), "origin": s(a, "origin").unwrap_or_else(|| "broker".into()) } }))?;
                json!({ "message": msg, "note": "un backtest décrit le passé sous hypothèses ; ce n'est pas une prédiction" })
            }
            "aegis_quick_lab" => {
                let msg = self.backend.command(json!({ "type": "quick_lab", "args": { "id": s(a, "id"), "symbol": s(a, "symbol"), "hours": a["hours"].as_i64().unwrap_or(24), "data_origin": s(a, "data_origin").unwrap_or_else(|| "broker".into()) } }))?;
                json!({ "message": msg })
            }
            "aegis_results" => {
                let bt = self.section("last_backtest")?;
                let st = self.section("studio")?;
                json!({ "last_backtest": if bt.is_null() { Value::Null } else { pick(&bt, &["run", "full", "segments", "walk_forward"]) }, "quick_lab": st["quicklab"], "quick_lab_running": st["quicklab_running"] })
            }
            "aegis_launch_demo" => {
                if s(a, "confirm").as_deref() != Some("DEMO") {
                    return Err("confirmation absente : passer confirm = \"DEMO\"".into());
                }
                let v = self.summary()?;
                if v["account"]["trade_mode"] != "demo" {
                    return Err(format!("refusé : le compte connecté n'est pas un compte de démonstration ({})", v["account"]["trade_mode"]));
                }
                let msg = self.backend.command(json!({ "type": "launch_strategy", "args": { "id": s(a, "id"), "kind": "demo", "symbols": a["symbols"], "note": format!("[MCP] {}", s(a, "note").unwrap_or_default()) } }))?;
                json!({ "message": msg })
            }
            "aegis_stop_launch" => {
                let msg = self.backend.command(json!({ "type": "stop_launch", "args": { "launch_id": s(a, "launch_id"), "reason": format!("[MCP] {}", s(a, "reason").unwrap_or_default()) } }))?;
                json!({ "message": msg })
            }
            other => return Err(format!("outil inconnu `{other}`")),
        })
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> Value {
        let tool = tools().into_iter().find(|t| t.name == name);
        let (allowed, why) = match &tool {
            None => (false, format!("outil inconnu `{name}`")),
            Some(t) if !self.perms.contains(&t.permission) => (false, format!("permission `{}` non accordée à ce serveur MCP", t.permission.as_str())),
            Some(_) => (true, String::new()),
        };
        let started = std::time::Instant::now();
        let outcome = if allowed { self.run(name, args) } else { Err(why.clone()) };
        self.journal(json!({
            "ts_ms": aegis_types::now_ms(),
            "tool": name,
            "arguments": args,
            "decision": if allowed { "allowed" } else { "refused" },
            "ok": outcome.is_ok(),
            "error": outcome.as_ref().err(),
            "elapsed_ms": started.elapsed().as_millis() as u64,
        }));
        match outcome {
            Ok(v) => json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }], "isError": false }),
            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
        }
    }

    /// Handle one JSON-RPC message; `None` for notifications.
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg["method"].as_str().unwrap_or("");
        let id = id?; // notifications (initialized, cancelled...) need no answer
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => {
                let asked = msg["params"]["protocolVersion"].as_str().unwrap_or("");
                let v = if PROTOCOL_VERSIONS.contains(&asked) { asked } else { PROTOCOL_VERSIONS[0] };
                Ok(json!({
                    "protocolVersion": v,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "aegis", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": format!("AEGIS (trading MT5). Permissions de ce serveur : {}. Données réelles du moteur ; un terminal « simulator » produit des données fictives. Aucun outil ne trade sur un compte réel, ne modifie les limites de risque ni le mode. Ne présentez jamais une force de signal ou un backtest comme une certitude.", self.perms.iter().map(|p| p.as_str()).collect::<Vec<_>>().join(", ")),
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools().into_iter().filter(|t| self.perms.contains(&t.permission)).map(|t| json!({ "name": t.name, "description": t.description, "inputSchema": (t.schema)() })).collect::<Vec<_>>() })),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("").to_string();
                let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
                Ok(self.call_tool(&name, &args))
            }
            "resources/list" => Ok(json!({ "resources": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            other => Err((-32601, format!("méthode inconnue `{other}`"))),
        };
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
        })
    }

    /// Serve until stdin closes.
    pub fn serve_stdio(&mut self) -> std::io::Result<()> {
        let stdin = std::io::stdin();
        let mut out = std::io::stdout().lock();
        for line in stdin.lock().lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let reply = match serde_json::from_str::<Value>(&line) {
                Ok(Value::Array(batch)) => {
                    let r: Vec<Value> = batch.iter().filter_map(|m| self.handle(m)).collect();
                    (!r.is_empty()).then_some(Value::Array(r))
                }
                Ok(m) => self.handle(&m),
                Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("JSON invalide: {e}") } })),
            };
            if let Some(r) = reply {
                writeln!(out, "{r}")?;
                out.flush()?;
            }
        }
        Ok(())
    }
}
