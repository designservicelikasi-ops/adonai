//! MT5 settings file (`.set`) for the AEGIS connector, built from the engine's configuration.
//!
//! Under Wine (MetaTrader 5 for macOS / Linux) the shared key cannot be pasted into the
//! Expert Advisor's input dialog: the field stays empty and the EA stops with
//! `INIT_PARAMETERS_INCORRECT` (seen three times during the 2026-12-03 demo test). Loading a
//! `.set` file with the "Load" button of the Inputs tab works. MetaTrader writes these files in
//! UTF-16LE with a byte-order mark; the same format is produced here.

use crate::config::{resolve_shared_key, ConfigLoadError, EngineConfig};
use std::net::SocketAddr;

/// Suggested file name (MetaTrader lists the files of `MQL5/Presets`).
pub const PRESET_FILE_NAME: &str = "AEGIS-connector.set";

/// Text of the settings file for a connector reaching the engine at `host:port`.
///
/// `bridge_addr` is the address the bridge really listens on (its port may differ from the
/// configuration when it says `:0`). When it listens on every interface (`0.0.0.0`), the
/// address the terminal must use cannot be known here: `host` must then be given, otherwise
/// `127.0.0.1` is written and a comment says so.
pub fn connector_preset(cfg: &EngineConfig, bridge_addr: SocketAddr, host: Option<&str>) -> Result<String, ConfigLoadError> {
    let (key, _) = resolve_shared_key(cfg)?;
    let key = String::from_utf8(key).map_err(|_| ConfigLoadError::Invalid("the shared key is not valid text".into()))?;
    let ip = bridge_addr.ip();
    let (host, note) = match host.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => (h.to_string(), None),
        None if ip.is_unspecified() => (
            "127.0.0.1".to_string(),
            Some(format!("; ATTENTION: le moteur écoute sur toutes les interfaces ({bridge_addr}); remplacez InpHost par l'adresse de la machine du moteur si MT5 tourne ailleurs")),
        ),
        None => (ip.to_string(), None),
    };
    for (name, v) in [("host", host.as_str()), ("key", key.as_str())] {
        if v.contains(['\r', '\n', '=']) {
            return Err(ConfigLoadError::Invalid(format!("{name} contains a character a .set file cannot hold")));
        }
    }
    let symbols = cfg.engine.symbols.join(",");
    let mut lines = vec![
        "; AEGIS - réglages du connecteur MT5 (AegisConnector), produits par le moteur".to_string(),
        "; Onglet Paramètres de l'EA > Charger : choisir ce fichier. Ne le partagez pas : il contient la clé partagée.".to_string(),
    ];
    lines.extend(note);
    lines.extend([
        format!("InpHost={host}"),
        format!("InpPort={}", bridge_addr.port()),
        format!("InpSharedKey={key}"),
        format!("InpSymbols={symbols}"),
        format!("InpMagic={}", cfg.execution.magic),
        // Never written as true: allowing new entries on a real account stays a manual decision.
        "InpAllowRealAccount=false".to_string(),
        "InpTimerMs=100".to_string(),
    ]);
    Ok(lines.join("\r\n") + "\r\n")
}

/// Bytes of a `.set` file as MetaTrader writes it: UTF-16LE with a byte-order mark.
pub fn encode_set_file(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_with_key(dir: &str) -> EngineConfig {
        let mut cfg = EngineConfig::default();
        let d = std::env::temp_dir().join(format!("aegis-preset-{dir}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("shared.key"), "0123456789abcdef0123456789abcdef\n").unwrap();
        cfg.engine.data_dir = d;
        cfg.bridge.shared_key_env = "AEGIS_PRESET_TEST_KEY_NOT_SET".into();
        cfg.engine.symbols = vec!["EURUSD".into(), "XAUUSD".into()];
        cfg
    }

    #[test]
    fn preset_carries_the_engine_settings() {
        let cfg = cfg_with_key("a");
        let text = connector_preset(&cfg, "127.0.0.1:7880".parse().unwrap(), None).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.contains(&"InpHost=127.0.0.1"));
        assert!(lines.contains(&"InpPort=7880"));
        assert!(lines.contains(&"InpSharedKey=0123456789abcdef0123456789abcdef"));
        assert!(lines.contains(&"InpSymbols=EURUSD,XAUUSD"));
        assert!(lines.contains(&format!("InpMagic={}", cfg.execution.magic).as_str()));
        assert!(lines.contains(&"InpAllowRealAccount=false"));
        assert!(text.ends_with("\r\n") && !text.contains("ATTENTION"));
    }

    #[test]
    fn every_interface_needs_an_explicit_host() {
        let cfg = cfg_with_key("b");
        let text = connector_preset(&cfg, "0.0.0.0:7878".parse().unwrap(), None).unwrap();
        assert!(text.contains("ATTENTION") && text.contains("InpHost=127.0.0.1"));
        let text = connector_preset(&cfg, "0.0.0.0:7878".parse().unwrap(), Some("192.168.1.20")).unwrap();
        assert!(text.contains("InpHost=192.168.1.20") && !text.contains("ATTENTION"));
        assert!(connector_preset(&cfg, "0.0.0.0:7878".parse().unwrap(), Some("a\r\nInpAllowRealAccount=true")).is_err());
    }

    #[test]
    fn file_is_utf16le_with_a_byte_order_mark() {
        let b = encode_set_file("InpPort=7880\r\n");
        assert_eq!(&b[..4], &[0xFF, 0xFE, b'I', 0]);
        assert_eq!(b.len(), 2 + 2 * "InpPort=7880\r\n".len());
        let accent = encode_set_file("é");
        assert_eq!(accent, vec![0xFF, 0xFE, 0xE9, 0x00]);
    }
}
