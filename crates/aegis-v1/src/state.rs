//! What V1 must remember across restarts (`<data_dir>/v1-state.json`): the last minute
//! evaluated (no second evaluation of the same minute) and the last entry (re-entry delay).

use crate::settings::write_atomic;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const STATE_FILE: &str = "v1-state.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct V1State {
    pub symbol: String,
    /// Opening of the last M1 minute evaluated (broker time).
    pub last_evaluated_m1: Option<i64>,
    /// Last entry really sent (broker time) and its order id.
    pub last_entry_ts: Option<i64>,
    pub last_entry_cid: Option<String>,
}

impl V1State {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join(STATE_FILE)
    }

    /// The saved state for `symbol`; a fresh one when none was saved or it was for another
    /// symbol. A malformed file is an error (never silently reset).
    pub fn load(data_dir: &Path, symbol: &str) -> Result<V1State, String> {
        let p = Self::path(data_dir);
        let fresh = V1State { symbol: symbol.into(), ..Default::default() };
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(fresh),
            Err(e) => return Err(format!("{} illisible : {e}", p.display())),
        };
        let s: V1State = serde_json::from_str(&text).map_err(|e| format!("{} mal formé : {e}", p.display()))?;
        Ok(if s.symbol == symbol { s } else { fresh })
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        write_atomic(&Self::path(data_dir), &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_survives_a_restart_and_is_per_symbol() {
        let d = std::env::temp_dir().join(format!("aegis-v1-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(V1State::load(&d, "EURUSD").unwrap().last_evaluated_m1, None);
        let s = V1State { symbol: "EURUSD".into(), last_evaluated_m1: Some(60_000), last_entry_ts: Some(70_000), last_entry_cid: Some("v1-EURUSD-1".into()) };
        s.save(&d).unwrap();
        assert_eq!(V1State::load(&d, "EURUSD").unwrap(), s);
        assert_eq!(V1State::load(&d, "GBPUSD").unwrap().last_entry_ts, None);
        std::fs::write(V1State::path(&d), "nope").unwrap();
        assert!(V1State::load(&d, "EURUSD").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
