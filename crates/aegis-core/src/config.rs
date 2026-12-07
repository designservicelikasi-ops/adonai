//! Engine configuration (TOML file + environment variables for secrets).

use aegis_execution::ExecConfig;
use aegis_learning::GateCriteria;
use aegis_market::MarketConfig;
use aegis_risk::RiskConfig;
use aegis_types::Timeframe;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EngineSection {
    /// Directory holding the database, logs, backups and the key file.
    pub data_dir: PathBuf,
    /// Instruments AEGIS is allowed to trade. Empty = every instrument the terminal sends.
    pub symbols: Vec<String>,
    /// Timeframes on which strategies are evaluated.
    pub signal_timeframes: Vec<Timeframe>,
    /// Bars of history requested from the terminal for each timeframe at connection.
    pub history_bars: u32,
}

impl Default for EngineSection {
    fn default() -> Self {
        EngineSection {
            data_dir: PathBuf::from("data"),
            symbols: Vec::new(),
            signal_timeframes: vec![Timeframe::M1, Timeframe::M5],
            history_bars: 5_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BridgeSection {
    /// Address the MT5 connector connects to. Keep it on loopback or a private network.
    pub listen: String,
    pub max_skew_ms: i64,
    /// The connection is dropped when the terminal stays silent this long.
    pub peer_timeout_ms: i64,
    /// Environment variable holding the shared key (at least 16 characters).
    pub shared_key_env: String,
}

impl Default for BridgeSection {
    fn default() -> Self {
        BridgeSection {
            listen: "127.0.0.1:7878".into(),
            max_skew_ms: 30_000,
            peer_timeout_ms: 10_000,
            shared_key_env: "AEGIS_SHARED_KEY".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ApiSection {
    /// Control API used by AEGIS Desktop (local or remote).
    pub enabled: bool,
    /// Loopback by default. On a VPS: "0.0.0.0:7879" with TLS (and a firewall rule).
    pub listen: String,
    /// Environment variable holding the bearer token; otherwise `<data_dir>/api.token` is created.
    pub token_env: String,
    /// HTTPS with a self-signed certificate pinned by the desktop.
    pub tls: bool,
    /// Extra host names / addresses written into the certificate (e.g. the VPS IP).
    pub tls_names: Vec<String>,
}

impl Default for ApiSection {
    fn default() -> Self {
        ApiSection { enabled: true, listen: "127.0.0.1:7879".into(), token_env: "AEGIS_API_TOKEN".into(), tls: true, tls_names: Vec::new() }
    }
}

/// Unattended operation (VPS): heartbeat, scheduled backups, alerts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OpsSection {
    /// Write `<data_dir>/heartbeat` (current time) every 10 seconds for external watchdogs.
    pub heartbeat_file: bool,
    /// Automatic database backup period in hours. 0 = off.
    pub backup_interval_hours: u32,
    /// Automatic backups kept (older ones are deleted).
    pub backup_keep: usize,
    /// Optional webhook receiving every alert (critical and warning) as JSON (POST). Empty = alerts only in the view and logs.
    pub alert_webhook_url: String,
    /// Optional Telegram chat (numeric id, e.g. "-1001234567890", or "@channel") receiving every
    /// alert. Empty = off. The bot token is NEVER in the configuration: it is read from the
    /// environment variable named by `telegram_token_env` at send time and never logged.
    pub telegram_chat_id: String,
    pub telegram_token_env: String,
    /// Alert when the terminal stays disconnected this long in an automatic mode, in seconds.
    pub disconnect_alert_s: i64,
}

impl Default for OpsSection {
    fn default() -> Self {
        OpsSection { heartbeat_file: true, backup_interval_hours: 24, backup_keep: 14, alert_webhook_url: String::new(), telegram_chat_id: String::new(), telegram_token_env: "AEGIS_TELEGRAM_TOKEN".into(), disconnect_alert_s: 60 }
    }
}

/// Read-only Telegram bot (`aegisd run`): answers /status, /results... from the engine's real
/// state, only to the listed Telegram users. It has NO command that trades, changes the risk
/// limits or the mode. The token comes from the environment variable `ops.telegram_token_env`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TelegramSection {
    pub bot_enabled: bool,
    /// Numeric Telegram user ids allowed to read (ask @userinfobot). Everyone else is refused
    /// and the attempt is logged (id only).
    pub allowed_user_ids: Vec<i64>,
    /// Events sent to the allowed users: "connection", "positions", "orders", "protections",
    /// "backtests", "report". Empty = no notification.
    pub notify: Vec<String>,
    /// Periodic results report (needs "report" in `notify`), minutes. 0 = off.
    pub report_interval_min: u32,
    /// At most this many notifications per minute; identical texts within 10 minutes are sent once.
    pub max_notifications_per_minute: u32,
    /// Long-polling wait of `getUpdates`, seconds.
    pub poll_timeout_s: u64,
}

impl Default for TelegramSection {
    fn default() -> Self {
        TelegramSection {
            bot_enabled: false,
            allowed_user_ids: Vec::new(),
            notify: ["connection", "positions", "orders", "protections", "backtests"].map(String::from).to_vec(),
            report_interval_min: 0,
            max_notifications_per_minute: 6,
            poll_timeout_s: 25,
        }
    }
}

pub const TELEGRAM_EVENTS: [&str; 6] = ["connection", "positions", "orders", "protections", "backtests", "report"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct LearningSection {
    /// Model artifact to load at start-up. Empty = no model.
    pub model_path: String,
    pub gate: GateCriteria,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct SafetySection {
    /// LIVE AUTO cannot even be requested unless this is set to true in the file.
    pub live_trading_enabled: bool,
}

/// AEGIS AUTONOMY COMMANDER.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AutonomySection {
    /// Profile without a grant: "observer" (no automatic research) or "research_autonomy".
    /// A choice made in the application wins over the file.
    pub default_profile: aegis_autonomy::Profile,
    /// Duration of a LIVE grant made through `set_mode` (hours, 1..168).
    pub live_default_hours: i64,
}

impl Default for AutonomySection {
    fn default() -> Self {
        AutonomySection { default_profile: aegis_autonomy::Profile::ResearchAutonomy, live_default_hours: 8 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RetentionSection {
    pub candle_days: i64,
    pub snapshot_days: i64,
}

impl Default for RetentionSection {
    fn default() -> Self {
        RetentionSection { candle_days: 1_095, snapshot_days: 180 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct EngineConfig {
    pub engine: EngineSection,
    pub bridge: BridgeSection,
    pub api: ApiSection,
    /// Initial risk limits. Once changed in the application, the stored version wins.
    pub risk: RiskConfig,
    pub market: MarketConfig,
    pub execution: ExecConfig,
    pub learning: LearningSection,
    /// Probability Engine (P(TP before SL)) training and display settings.
    pub probability: aegis_probability::ProbabilityConfig,
    /// Economic calendar and news-based trading recommendation.
    pub news: aegis_news::NewsConfig,
    /// Shadow Intelligence (independent paper trading, champion/challenger).
    pub shadow: aegis_shadow::ShadowConfig,
    /// Micro-profit brain: target choice in a net gain range, lessons from real trades.
    pub brain: aegis_brain::BrainConfig,
    pub ops: OpsSection,
    /// Read-only Telegram bot (results on a phone).
    pub telegram: TelegramSection,
    pub safety: SafetySection,
    pub autonomy: AutonomySection,
    /// Market regime, multi-timeframe and opportunity scanner settings.
    pub intelligence: crate::scanner::IntelligenceSection,
    /// Micro-Profit 2.0: net targets studied for every decision.
    pub micro: crate::recovery::MicroSection,
    /// Model drift guard and research resources.
    pub models: crate::learning::ModelsSection,
    pub retention: RetentionSection,
    /// AEGIS 3.0 tick-first pipeline (sequencing, features, tick strategies, fusion, exits, Fast Learning).
    pub tick: crate::tickflow::TickSection,
    /// Tick Data Lab (compressed tick archive).
    pub ticklab: aegis_ticklab::LabConfig,
    /// AEGIS 3.0 News Intelligence (external sources, clusters, shocks, market reactions).
    pub news_intel: crate::newsintel::NewsIntelSection,
    /// Strategy Studio (named V1–V6, user strategies, manual launches, Quick Lab).
    pub studio: StudioSection,
    /// AEGIS V1: automatic collection of the terminal's tick history at each connection.
    pub collect: crate::collect::CollectSection,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StudioSection {
    /// A strategy WITHOUT an individual stop-loss still gets the Risk Guardian's emergency
    /// stop at the broker, at this multiple of the strategy's stop distance (and the volume
    /// is sized on it, so the risk per trade stays within the limit).
    pub no_stop_emergency_multiple: f64,
}

impl Default for StudioSection {
    fn default() -> Self {
        StudioSection { no_stop_emergency_multiple: 4.0 }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigLoadError {
    #[error("cannot read {0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("configuration file is invalid: {0}")]
    Parse(String),
    #[error("configuration rejected: {0}")]
    Invalid(String),
}

impl EngineConfig {
    /// Load a TOML file. A missing file yields the defaults; an invalid one is an error.
    pub fn load(path: &Path) -> Result<EngineConfig, ConfigLoadError> {
        let cfg = if path.exists() {
            let text = std::fs::read_to_string(path).map_err(|e| ConfigLoadError::Io(path.to_path_buf(), e))?;
            toml::from_str(&text).map_err(|e| ConfigLoadError::Parse(e.to_string()))?
        } else {
            EngineConfig::default()
        };
        let mut cfg = cfg;
        cfg.ensure_v1_timeframes();
        cfg.validate()?;
        Ok(cfg)
    }

    /// AEGIS V1 reads M1 and M2: both are always built, stored and requested from the terminal,
    /// even when an older configuration file does not list M2.
    pub fn ensure_v1_timeframes(&mut self) {
        for tf in [Timeframe::M1, Timeframe::M2] {
            if !self.market.timeframes.contains(&tf) {
                self.market.timeframes.push(tf);
            }
        }
        self.market.timeframes.sort();
        self.market.timeframes.dedup();
    }

    pub fn validate(&self) -> Result<(), ConfigLoadError> {
        let bad = |m: String| Err(ConfigLoadError::Invalid(m));
        self.risk.validate().map_err(|e| ConfigLoadError::Invalid(e.to_string()))?;
        self.probability.validate().map_err(|e| ConfigLoadError::Invalid(format!("probability: {e}")))?;
        self.news.validate().map_err(ConfigLoadError::Invalid)?;
        self.brain.validate().map_err(ConfigLoadError::Invalid)?;
        self.intelligence.validate().map_err(ConfigLoadError::Invalid)?;
        self.micro.validate().map_err(ConfigLoadError::Invalid)?;
        self.models.validate().map_err(ConfigLoadError::Invalid)?;
        self.tick.validate().map_err(ConfigLoadError::Invalid)?;
        if !(self.studio.no_stop_emergency_multiple.is_finite() && (1.5..=20.0).contains(&self.studio.no_stop_emergency_multiple)) {
            return Err(ConfigLoadError::Invalid("studio.no_stop_emergency_multiple must be within 1.5..20".into()));
        }
        self.ticklab.validate().map_err(ConfigLoadError::Invalid)?;
        self.collect.validate().map_err(ConfigLoadError::Invalid)?;
        self.news_intel.validate().map_err(ConfigLoadError::Invalid)?;
        if self.autonomy.default_profile.needs_grant() {
            return bad("autonomy.default_profile must be observer or research_autonomy (trading profiles need an explicit grant)".into());
        }
        if !(1..=168).contains(&self.autonomy.live_default_hours) {
            return bad("autonomy.live_default_hours must be within 1..168".into());
        }
        if self.engine.signal_timeframes.is_empty() {
            return bad("engine.signal_timeframes must not be empty".into());
        }
        for tf in &self.engine.signal_timeframes {
            if !self.market.timeframes.contains(tf) {
                return bad(format!("signal timeframe {tf} is not in market.timeframes"));
            }
        }
        if self.market.timeframes.iter().any(|t| *t > Timeframe::H1) {
            return bad("market.timeframes above H1 are not supported (broker bars are not UTC-aligned)".into());
        }
        if !(1..=5_000).contains(&self.engine.history_bars) {
            return bad("engine.history_bars must be within 1..5000".into());
        }
        if !(1_000..=300_000).contains(&self.bridge.max_skew_ms) || !(3_000..=300_000).contains(&self.bridge.peer_timeout_ms) {
            return bad("bridge timings out of range".into());
        }
        if self.bridge.listen.parse::<std::net::SocketAddr>().is_err() {
            return bad(format!("bridge.listen `{}` is not an address", self.bridge.listen));
        }
        if !self.ops.alert_webhook_url.is_empty() && !self.ops.alert_webhook_url.starts_with("https://") && !self.ops.alert_webhook_url.starts_with("http://127.0.0.1") {
            return bad("ops.alert_webhook_url must be https:// (or http://127.0.0.1 for a local relay)".into());
        }
        if !self.ops.telegram_chat_id.is_empty() && !crate::ops::valid_telegram_chat(&self.ops.telegram_chat_id) {
            return bad("ops.telegram_chat_id must be a numeric chat id or @channel_name".into());
        }
        if self.ops.telegram_token_env.is_empty() || !self.ops.telegram_token_env.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return bad("ops.telegram_token_env must be an environment variable name".into());
        }
        if self.telegram.bot_enabled && self.telegram.allowed_user_ids.is_empty() {
            return bad("telegram.bot_enabled needs at least one id in telegram.allowed_user_ids".into());
        }
        if self.telegram.allowed_user_ids.iter().any(|id| *id <= 0) {
            return bad("telegram.allowed_user_ids must be positive Telegram user ids".into());
        }
        if let Some(e) = self.telegram.notify.iter().find(|e| !TELEGRAM_EVENTS.contains(&e.as_str())) {
            return bad(format!("telegram.notify: unknown event `{e}` (allowed: {})", TELEGRAM_EVENTS.join(", ")));
        }
        if !(1..=50).contains(&self.telegram.poll_timeout_s) || !(1..=60).contains(&self.telegram.max_notifications_per_minute) || self.telegram.report_interval_min > 7 * 24 * 60 {
            return bad("telegram settings out of range (poll_timeout_s 1..50, max_notifications_per_minute 1..60, report_interval_min ≤ 10080)".into());
        }
        if self.ops.backup_interval_hours > 24 * 30 || !(1..=1_000).contains(&self.ops.backup_keep) || !(5..=86_400).contains(&self.ops.disconnect_alert_s) {
            return bad("ops settings out of range".into());
        }
        if self.api.enabled && self.api.listen.parse::<std::net::SocketAddr>().is_err() {
            return bad(format!("api.listen `{}` is not an address", self.api.listen));
        }
        if self.api.enabled && !self.api.tls && !self.api.listen.starts_with("127.0.0.1") && !self.api.listen.starts_with("[::1]") {
            return bad("api.tls = false is only allowed on the loopback address".into());
        }
        if self.execution.magic <= 0 || !(1_000..=60_000).contains(&self.execution.result_timeout_ms) {
            return bad("execution settings out of range".into());
        }
        Ok(())
    }

    pub fn db_path(&self) -> PathBuf {
        self.engine.data_dir.join("aegis.db")
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }
}

/// Resolve the API bearer token: environment variable first, otherwise a private
/// token file in the data directory (created on first use, 48 hex characters).
pub fn resolve_api_token(cfg: &EngineConfig) -> Result<(String, String), ConfigLoadError> {
    if let Ok(v) = std::env::var(&cfg.api.token_env) {
        let v = v.trim().to_string();
        if v.len() < 24 {
            return Err(ConfigLoadError::Invalid(format!("{} must contain at least 24 characters", cfg.api.token_env)));
        }
        return Ok((v, format!("variable d'environnement {}", cfg.api.token_env)));
    }
    let path = cfg.engine.data_dir.join("api.token");
    if !path.exists() {
        std::fs::create_dir_all(&cfg.engine.data_dir).map_err(|e| ConfigLoadError::Io(cfg.engine.data_dir.clone(), e))?;
        write_private(&path, &hex::encode(rand::random::<[u8; 24]>())).map_err(|e| ConfigLoadError::Io(path.clone(), e))?;
    }
    let t = std::fs::read_to_string(&path).map_err(|e| ConfigLoadError::Io(path.clone(), e))?.trim().to_string();
    if t.len() < 24 {
        return Err(ConfigLoadError::Invalid(format!("{} is too short", path.display())));
    }
    Ok((t, format!("fichier {}", path.display())))
}

/// Resolve the shared key: environment variable first, otherwise a key file in
/// the data directory, created with owner-only permissions on first use.
/// The key is never written to the configuration file or to the logs.
pub fn resolve_shared_key(cfg: &EngineConfig) -> Result<(Vec<u8>, String), ConfigLoadError> {
    if let Ok(v) = std::env::var(&cfg.bridge.shared_key_env) {
        let v = v.trim().to_string();
        if v.len() < aegis_protocol::MIN_KEY_BYTES {
            return Err(ConfigLoadError::Invalid(format!(
                "{} must contain at least {} characters",
                cfg.bridge.shared_key_env,
                aegis_protocol::MIN_KEY_BYTES
            )));
        }
        return Ok((v.into_bytes(), format!("variable d'environnement {}", cfg.bridge.shared_key_env)));
    }
    let path = cfg.engine.data_dir.join("shared.key");
    if !path.exists() {
        std::fs::create_dir_all(&cfg.engine.data_dir).map_err(|e| ConfigLoadError::Io(cfg.engine.data_dir.clone(), e))?;
        let key = hex::encode(rand::random::<[u8; 32]>());
        write_private(&path, &key).map_err(|e| ConfigLoadError::Io(path.clone(), e))?;
    }
    let key = std::fs::read_to_string(&path).map_err(|e| ConfigLoadError::Io(path.clone(), e))?.trim().to_string();
    if key.len() < aegis_protocol::MIN_KEY_BYTES {
        return Err(ConfigLoadError::Invalid(format!("{} is too short", path.display())));
    }
    Ok((key.into_bytes(), format!("fichier {}", path.display())))
}

fn write_private(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(content.as_bytes())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shipped_example_configuration_loads_and_validates() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/aegis.example.toml");
        let cfg = EngineConfig::load(&path).unwrap_or_else(|e| panic!("config/aegis.example.toml: {e:?}"));
        cfg.validate().unwrap();
        cfg.risk.validate().unwrap();
        assert_eq!(cfg.risk.stops.mode, aegis_risk::StopMode::Strategy);
        assert_eq!(cfg.risk.missing_stop_policy, aegis_risk::MissingStopPolicy::Restore);
        assert!(cfg.collect.enabled && cfg.collect.history_hours == 24);
        assert!(cfg.market.timeframes.contains(&Timeframe::M2));
    }

    #[test]
    fn m1_and_m2_are_always_built_even_when_an_old_file_omits_them() {
        let d = tmp();
        let p = d.join("old.toml");
        std::fs::write(&p, "[market]\ntimeframes = [\"M5\", \"H1\"]\n[engine]\nsignal_timeframes = [\"M5\"]\n").unwrap();
        let cfg = EngineConfig::load(&p).unwrap();
        assert_eq!(cfg.market.timeframes, vec![Timeframe::M1, Timeframe::M2, Timeframe::M5, Timeframe::H1]);
        std::fs::write(&p, "[collect]\nhistory_hours = 500\n").unwrap();
        assert!(EngineConfig::load(&p).is_err(), "collect settings are validated");
    }

    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("aegis-cfg-{}", aegis_types::new_id("t")));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn defaults_are_safe_and_roundtrip_through_toml() {
        let cfg = EngineConfig::default();
        cfg.validate().unwrap();
        assert!(!cfg.safety.live_trading_enabled, "live trading is off by default");
        assert!(cfg.api.enabled && cfg.api.tls, "the control API is on, encrypted");
        assert!(cfg.bridge.listen.starts_with("127.0.0.1"), "loopback only by default");
        assert!(cfg.api.listen.starts_with("127.0.0.1"), "loopback only by default");
        let back: EngineConfig = toml::from_str(&cfg.to_toml()).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn missing_file_gives_defaults_and_bad_files_are_rejected() {
        let dir = tmp();
        assert_eq!(EngineConfig::load(&dir.join("absent.toml")).unwrap(), EngineConfig::default());
        let p = dir.join("a.toml");
        std::fs::write(&p, "[risk]\nrisk_per_trade_pct = 80.0\n").unwrap();
        assert!(matches!(EngineConfig::load(&p), Err(ConfigLoadError::Invalid(_))));
        std::fs::write(&p, "[safety]\nlive_trading_enbled = true\n").unwrap();
        assert!(matches!(EngineConfig::load(&p), Err(ConfigLoadError::Parse(_))), "typos are errors, not ignored");
        std::fs::write(&p, "[engine]\nsignal_timeframes = [\"H4\"]\n").unwrap();
        assert!(EngineConfig::load(&p).is_err());
        std::fs::write(&p, "[bridge]\nlisten = \"not-an-address\"\n").unwrap();
        assert!(EngineConfig::load(&p).is_err());
        std::fs::write(&p, "[risk]\nrisk_per_trade_pct = 0.25\n[safety]\nlive_trading_enabled = false\n").unwrap();
        assert_eq!(EngineConfig::load(&p).unwrap().risk.risk_per_trade_pct, 0.25);
    }

    #[test]
    fn shared_key_file_is_created_private_and_stable() {
        let dir = tmp();
        let mut cfg = EngineConfig::default();
        cfg.engine.data_dir = dir.clone();
        cfg.bridge.shared_key_env = "AEGIS_TEST_KEY_THAT_IS_NOT_SET".into();
        let (k1, source) = resolve_shared_key(&cfg).unwrap();
        assert_eq!(k1.len(), 64);
        assert!(source.contains("shared.key"));
        let (k2, _) = resolve_shared_key(&cfg).unwrap();
        assert_eq!(k1, k2, "the key is generated once");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("shared.key")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        std::fs::write(dir.join("shared.key"), "short").unwrap();
        assert!(resolve_shared_key(&cfg).is_err());
    }
}
