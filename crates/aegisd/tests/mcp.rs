//! MCP server against a REAL engine (control API on loopback) connected to the SIMULATOR.
//! The JSON-RPC exchange is the one an MCP client sends; no model is involved here.

use aegis_core::{resolve_shared_key, start, EngineConfig};
use aegis_types::{new_id, now_ms};
use aegisd::mcp::{parse_permissions, McpServer};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &str = "mcp-test-token-0123456789-abcdef";

fn call(srv: &mut McpServer<aegis_client::Client>, id: i64, name: &str, args: Value) -> (bool, String) {
    let r = srv.handle(&json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } })).unwrap();
    let res = &r["result"];
    (res["isError"].as_bool().unwrap(), res["content"][0]["text"].as_str().unwrap().to_string())
}

#[test]
fn permissions_are_parsed_and_real_is_refused() {
    assert_eq!(parse_permissions("read,analysis").unwrap().len(), 2);
    assert!(parse_permissions("read,real").unwrap_err().contains("compte réel"));
    assert!(parse_permissions("trade").is_err());
    assert!(parse_permissions("").is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_tools_read_the_engine_and_respect_permissions() {
    let dir = std::env::temp_dir().join(format!("aegis-mcp-{}", new_id("t")));
    let mut cfg = EngineConfig::default();
    cfg.engine.data_dir = dir.clone();
    cfg.bridge.listen = "127.0.0.1:0".into();
    cfg.bridge.shared_key_env = "AEGIS_MCP_TEST_KEY_NOT_SET".into();
    cfg.news.enabled = false;
    cfg.news_intel.enabled = false;
    let engine = Arc::new(start(cfg.clone()).await.unwrap());
    let app = aegisd::router(engine.clone(), TOKEN.into()).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap() });

    let (psk, _) = resolve_shared_key(&cfg).unwrap();
    let sim = aegis_simterminal::spawn(aegis_simterminal::SimTerminalConfig::new(&engine.bridge_addr.to_string(), &psk).with_synthetic_history(300, now_ms(), 5));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while !(engine.snapshot().account.is_some() && engine.snapshot().connection.as_ref().is_some_and(|c| c.link.answered >= 1)) {
        assert!(tokio::time::Instant::now() < deadline, "simulator never connected");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let url = format!("http://{addr}");
    let audit_path = dir.join("mcp-audit.jsonl");
    let result = tokio::task::spawn_blocking(move || {
        let client = || aegis_client::Client::new(&aegis_client::Endpoint { url: url.clone(), token: TOKEN.into(), fingerprint: String::new() }).unwrap();
        let audit = std::fs::OpenOptions::new().create(true).append(true).open(&audit_path).unwrap();
        let mut srv = McpServer::new(client(), parse_permissions("read,analysis").unwrap(), Some(audit));

        // Handshake.
        let init = srv.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } } })).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(init["result"]["serverInfo"]["name"], "aegis");
        assert!(srv.handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let unknown = srv.handle(&json!({ "jsonrpc": "2.0", "id": 2, "method": "nope" })).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);

        // Only the tools of the granted permissions are listed.
        let list = srv.handle(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" })).unwrap();
        let names: Vec<String> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        assert!(names.contains(&"aegis_status".to_string()) && names.contains(&"aegis_explain_signals".to_string()));
        assert!(!names.iter().any(|n| n == "aegis_launch_demo" || n == "aegis_create_candidate" || n == "aegis_run_backtest"), "{names:?}");
        assert!(list["result"]["tools"].as_array().unwrap().iter().all(|t| t["inputSchema"]["type"] == "object"));

        // Read tools return the engine's real state.
        let (err, text) = call(&mut srv, 4, "aegis_status", json!({}));
        assert!(!err, "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["simulator"], true);
        assert_eq!(v["mode"], "monitor");
        let (err, text) = call(&mut srv, 5, "aegis_connection", json!({}));
        assert!(!err, "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert!(v["connection"]["link"]["answered"].as_u64().unwrap() >= 1);
        assert!(v["connection"].get("login").is_none(), "the account number is not given to a model");
        for t in ["aegis_market", "aegis_positions", "aegis_history", "aegis_risk", "aegis_performance", "aegis_explain_signals", "aegis_strategies"] {
            let (err, text) = call(&mut srv, 6, t, json!({}));
            assert!(!err, "{t}: {text}");
        }
        let (_, strategies) = call(&mut srv, 7, "aegis_strategies", json!({}));
        assert!(strategies.contains("m1m2_color"), "the base strategy is listed");

        // Outside the permissions: refused, nothing done.
        let (err, text) = call(&mut srv, 8, "aegis_create_candidate", json!({ "base": "m1m2_color", "params": {} }));
        assert!(err && text.contains("permission `candidates`"), "{text}");
        let (err, _) = call(&mut srv, 9, "aegis_launch_demo", json!({ "id": "m1m2_color", "symbols": ["EURUSD.sim"], "confirm": "DEMO" }));
        assert!(err);

        // With `candidates` and `demo`: a candidate is saved (not launched); a DEMO launch needs the confirmation.
        let mut srv2 = McpServer::new(client(), parse_permissions("read,candidates,demo").unwrap(), None);
        let (err, text) = call(&mut srv2, 10, "aegis_create_candidate", json!({ "base": "m1m2_color", "name": "M1M2 corps 2 pts", "params": { "min_body_points": 2.0 }, "note": "test" }));
        assert!(!err, "{text}");
        assert!(text.contains("\"launched\": false"));
        let (err, text) = call(&mut srv2, 11, "aegis_launch_demo", json!({ "id": "m1m2_color", "symbols": ["EURUSD.sim"], "confirm": "oui" }));
        assert!(err && text.contains("confirm"), "{text}");
        srv
    })
    .await
    .unwrap();
    drop(result);

    // The candidate exists, unlaunched; the journal recorded allowed and refused calls.
    let v = engine.snapshot();
    assert!(v.studio.definitions.iter().any(|d| d.name == "M1M2 corps 2 pts"), "candidate saved");
    assert!(v.studio.launches.iter().all(|l| l.strategy_id != "m1m2_color" || l.kind != aegis_core::studio::LaunchKind::Demo));
    let journal = std::fs::read_to_string(dir.join("mcp-audit.jsonl")).unwrap();
    assert!(journal.lines().any(|l| l.contains("\"decision\":\"refused\"") && l.contains("aegis_create_candidate")));
    assert!(journal.lines().any(|l| l.contains("\"decision\":\"allowed\"") && l.contains("aegis_status")));
    assert!(!journal.contains(TOKEN));

    sim.stop().await;
    engine.stop().await;
}
