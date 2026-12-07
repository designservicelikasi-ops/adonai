//! `aegisd` — headless AEGIS engine and command-line tools.
//!
//! ```text
//! aegisd [--config FILE] run [--simulator]
//! aegisd [--config FILE] backup
//! aegisd [--config FILE] restore --from BACKUP.db
//! aegisd [--config FILE] verify-audit
//! aegisd [--config FILE] generate-synthetic --symbol EURUSD.sim --tf M15 --bars 20000 [--seed 42]
//! aegisd [--config FILE] import-csv --file F.csv --symbol EURUSD --tf M15 [--utc-offset 2]
//! aegisd [--config FILE] backtest --strategy ema_trend --symbol EURUSD --tf M15 [--origin broker|synthetic]
//! aegisd [--config FILE] export-dataset --symbol EURUSD --tf M15 --out FILE.csv [--origin ..] [--horizon 4]
//! aegisd [--config FILE] verify-model --file models/model.json
//! aegisd [--config FILE] print-config
//! aegisd [--config FILE] train-probability --symbol EURUSD --tf M5 [--origin broker|synthetic]
//! aegisd [--config FILE] connector-preset --out AEGIS-connector.set [--host 192.168.1.20]   # MT5 settings file
//! aegisd [--config FILE] pairing              # address, TLS fingerprint and token for AEGIS Desktop
//! aegisd [--config FILE] mcp [--permissions read,analysis] [--url https://host:7879 --fingerprint AB:CD..]   # MCP server (stdio)
//! aegisd [--config FILE] systemd-unit [--user aegis]   # print a systemd service file (Linux)
//! aegisd [--config FILE] service-install | service-uninstall   # Windows service (administrator)
//! ```

use aegis_core::{resolve_api_token, start, Command, EngineConfig};
use aegis_data::Store;
use aegis_types::{DataOrigin, Timeframe};
use anyhow::{anyhow, bail, Context};
use std::collections::HashMap;
use std::path::PathBuf;

struct Args {
    command: String,
    opts: HashMap<String, String>,
    flags: Vec<String>,
}

fn parse_args() -> anyhow::Result<Args> {
    let mut command = String::new();
    let mut opts = HashMap::new();
    let mut flags = Vec::new();
    let mut it = std::env::args().skip(1).peekable();
    const FLAGS: [&str; 1] = ["simulator"];
    while let Some(a) = it.next() {
        if let Some(name) = a.strip_prefix("--") {
            let takes_value = !FLAGS.contains(&name) && it.peek().is_some_and(|v| !v.starts_with("--"));
            if takes_value {
                opts.insert(name.to_string(), it.next().expect("peeked"));
            } else {
                flags.push(name.to_string());
            }
        } else if command.is_empty() {
            command = a;
        } else {
            bail!("unexpected argument `{a}`");
        }
    }
    if command.is_empty() {
        command = "run".into();
    }
    Ok(Args { command, opts, flags })
}

impl Args {
    fn need(&self, key: &str) -> anyhow::Result<&str> {
        self.opts.get(key).map(String::as_str).ok_or_else(|| anyhow!("missing option --{key}"))
    }
    fn tf(&self) -> anyhow::Result<Timeframe> {
        let v = self.need("tf")?;
        Timeframe::parse(v).ok_or_else(|| anyhow!("unknown timeframe `{v}`"))
    }
    fn origin(&self) -> anyhow::Result<DataOrigin> {
        let v = self.opts.get("origin").map(String::as_str).unwrap_or("broker");
        DataOrigin::parse(v).ok_or_else(|| anyhow!("--origin must be `broker` or `synthetic`"))
    }
    fn num<T: std::str::FromStr>(&self, key: &str, default: T) -> anyhow::Result<T> {
        match self.opts.get(key) {
            Some(v) => v.parse().map_err(|_| anyhow!("--{key}: invalid number `{v}`")),
            None => Ok(default),
        }
    }
}

/// Start the engine on a private port, run one command, print its outcome, stop.
async fn one_shot(mut cfg: EngineConfig, command: Command) -> anyhow::Result<()> {
    cfg.bridge.listen = "127.0.0.1:0".into();
    cfg.news.enabled = false; // a one-shot tool has no use for the calendar
    cfg.news_intel.enabled = false;
    let engine = start(cfg).await?;
    let result = engine.command(command).await;
    let detail = engine.snapshot().last_backtest.clone();
    engine.shutdown().await;
    match result {
        Ok(msg) => {
            println!("{msg}");
            if let Some(bt) = detail {
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                    "run_id": bt.run.run_id, "origin": bt.run.origin.as_str(), "full": bt.full,
                    "segments": bt.segments, "walk_forward": bt.walk_forward,
                }))?);
                println!("NOTE: a backtest describes the past under stated assumptions. It is not a prediction.");
            }
            Ok(())
        }
        Err(e) => bail!("{e}"),
    }
}

fn main() -> anyhow::Result<()> {
    let args = parse_args()?;
    // The Windows service dispatcher blocks and creates its own runtime: it must not run inside one.
    #[cfg(windows)]
    if args.command == "service-run" {
        let config_path = PathBuf::from(args.opts.get("config").cloned().unwrap_or_else(|| "config/aegis.toml".into()));
        return aegisd::service::windows::run(&config_path);
    }
    tokio::runtime::Runtime::new()?.block_on(async_main(args))
}

async fn async_main(args: Args) -> anyhow::Result<()> {
    let config_path = PathBuf::from(args.opts.get("config").cloned().unwrap_or_else(|| "config/aegis.toml".into()));
    let cfg = EngineConfig::load(&config_path).with_context(|| format!("loading {}", config_path.display()))?;

    match args.command.as_str() {
        "print-config" => {
            println!("{}", cfg.to_toml());
            Ok(())
        }
        "restore" => {
            let from = PathBuf::from(args.need("from")?);
            Store::restore_from(&from, &cfg.db_path()).await?;
            println!("database restored from {} (previous file kept as aegis.db.before-restore)", from.display());
            Ok(())
        }
        "verify-audit" => {
            let store = Store::open(&cfg.db_path()).await?;
            let n = store.verify_audit_chain().await?;
            let ok = store.integrity_check().await?;
            println!("audit chain intact: {n} entries verified; database integrity: {}", if ok { "ok" } else { "FAILED" });
            if !ok {
                bail!("database integrity check failed");
            }
            Ok(())
        }
        "verify-model" => {
            let path = PathBuf::from(args.need("file")?);
            let model = aegis_learning::ModelArtifact::load(&path)?;
            let gate = model.gate(&cfg.learning.gate);
            println!("model {} — inference parity error {:e}", model.model_id, model.parity_error());
            println!("validation: AUC {:.4}, Brier {:.4} (baseline {:.4}), ECE {:.4}, {} samples, {} folds",
                model.validation.auc_mean, model.validation.brier_mean, model.validation.baseline_brier,
                model.validation.ece, model.validation.n_samples, model.validation.folds.len());
            if gate.passed {
                println!("GATE: PASSED — the model may act as a filter on execution");
            } else {
                println!("GATE: NOT PASSED — display only, no effect on execution");
                for f in gate.failures {
                    println!("  - {f}");
                }
            }
            Ok(())
        }
        "backup" => one_shot(cfg, Command::Backup).await,
        "generate-synthetic" => {
            let c = Command::GenerateSynthetic { symbol: args.need("symbol")?.into(), timeframe: args.tf()?, bars: args.num("bars", 20_000usize)?, seed: args.num("seed", 42u64)? };
            one_shot(cfg, c).await
        }
        "import-csv" => {
            let c = Command::ImportCsv { path: args.need("file")?.into(), symbol: args.need("symbol")?.into(), timeframe: args.tf()?, utc_offset_hours: args.num("utc-offset", 0i64)? };
            one_shot(cfg, c).await
        }
        "backtest" => {
            let c = Command::RunBacktest { strategy_id: args.need("strategy")?.into(), symbol: args.need("symbol")?.into(), timeframe: args.tf()?, origin: args.origin()?, params: Default::default() };
            one_shot(cfg, c).await
        }
        "export-dataset" => {
            let c = Command::ExportDataset { symbol: args.need("symbol")?.into(), timeframe: args.tf()?, origin: args.origin()?, horizon: args.num("horizon", 4usize)?, path: args.need("out")?.into() };
            one_shot(cfg, c).await
        }
        "run" => run(cfg, args.flags.iter().any(|f| f == "simulator")).await,
        "train-probability" => {
            let c = Command::TrainProbability { symbol: args.need("symbol")?.into(), timeframe: args.tf()?, origin: args.origin()? };
            one_shot(cfg, c).await
        }
        "connector-preset" => {
            let out = PathBuf::from(args.need("out")?);
            let addr: std::net::SocketAddr = cfg.bridge.listen.parse().with_context(|| format!("bridge.listen `{}`", cfg.bridge.listen))?;
            let text = aegis_core::connector_preset(&cfg, addr, args.opts.get("host").map(String::as_str))?;
            std::fs::write(&out, aegis_core::encode_set_file(&text)).with_context(|| format!("writing {}", out.display()))?;
            println!("Réglages du connecteur écrits dans {}", out.display());
            println!("Dans MT5 : onglet Paramètres de l'EA > Charger > ce fichier (copiez-le dans MQL5/Presets pour le voir directement).");
            println!("Ce fichier contient la clé partagée : ne le partagez pas.");
            Ok(())
        }
        "pairing" => {
            let (token, source) = resolve_api_token(&cfg)?;
            let scheme = if cfg.api.tls { "https" } else { "http" };
            println!("AEGIS Desktop — connexion à ce moteur");
            println!("  adresse      : {scheme}://{}", cfg.api.listen);
            if cfg.api.tls {
                aegisd::tls::install_crypto_provider();
                let files = aegisd::tls::ensure(&cfg.engine.data_dir.join("tls"), &cfg.api.tls_names)?;
                println!("  empreinte TLS: {}", files.fingerprint);
            }
            println!("  jeton        : {token}   ({source})");
            println!("Ne communiquez ce jeton qu'à vous-même: il donne le contrôle du moteur.");
            Ok(())
        }
        "mcp" => mcp(&cfg, &args),
        "systemd-unit" => {
            let exe = std::env::current_exe()?;
            let cfg_abs = std::fs::canonicalize(&config_path).unwrap_or(config_path.clone());
            let wd = std::env::current_dir()?;
            print!("{}", aegisd::service::systemd_unit(&exe, &cfg_abs, &wd, args.opts.get("user").map(String::as_str).unwrap_or("aegis")));
            Ok(())
        }
        #[cfg(windows)]
        "service-install" => {
            let cfg_abs = std::fs::canonicalize(&config_path).with_context(|| format!("{} must exist", config_path.display()))?;
            aegisd::service::windows::install(&cfg_abs)?;
            println!("service {} installé (démarrage automatique, redémarrage en cas d'échec)", aegisd::service::SERVICE_NAME);
            Ok(())
        }
        #[cfg(windows)]
        "service-uninstall" => {
            aegisd::service::windows::uninstall()?;
            println!("service {} supprimé", aegisd::service::SERVICE_NAME);
            Ok(())
        }
        #[cfg(not(windows))]
        "service-install" | "service-uninstall" | "service-run" => bail!("Windows only; on Linux use `aegisd systemd-unit`"),
        other => bail!("unknown command `{other}` (see the header of crates/aegisd/src/main.rs or docs/USER_MANUAL.md)"),
    }
}

/// MCP server on stdio, connected to the engine's control API (which must be running).
/// The token comes from the configuration's usual source (env variable or `<data_dir>/api.token`).
fn mcp(cfg: &EngineConfig, args: &Args) -> anyhow::Result<()> {
    let perms = aegisd::mcp::parse_permissions(args.opts.get("permissions").map(String::as_str).unwrap_or("read,analysis")).map_err(|e| anyhow!(e))?;
    let (token, _) = resolve_api_token(cfg)?;
    let url = match args.opts.get("url") {
        Some(u) => u.clone(),
        None => format!("{}://{}", if cfg.api.tls { "https" } else { "http" }, cfg.api.listen),
    };
    let fingerprint = match args.opts.get("fingerprint") {
        Some(f) => f.clone(),
        None if url.starts_with("https://") => {
            aegisd::tls::install_crypto_provider();
            aegisd::tls::ensure(&cfg.engine.data_dir.join("tls"), &cfg.api.tls_names)?.fingerprint
        }
        None => String::new(),
    };
    let client = aegis_client::Client::new(&aegis_client::Endpoint { url: url.clone(), token, fingerprint }).map_err(|e| anyhow!("{e}"))?;
    let logs = cfg.engine.data_dir.join("logs");
    std::fs::create_dir_all(&logs)?;
    let audit = std::fs::OpenOptions::new().create(true).append(true).open(logs.join("mcp-audit.jsonl"))?;
    eprintln!("AEGIS MCP: moteur {url}, permissions {}", perms.iter().map(|p| p.as_str()).collect::<Vec<_>>().join(","));
    if let Err(e) = client.health() {
        eprintln!("AEGIS MCP: le moteur ne répond pas encore ({e}) ; les outils renverront l'erreur tant qu'il est arrêté");
    }
    aegisd::mcp::McpServer::new(client, perms, Some(audit)).serve_stdio()?;
    Ok(())
}

async fn run(cfg: EngineConfig, simulator: bool) -> anyhow::Result<()> {
    aegisd::daemon::serve(cfg, simulator, async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
}
