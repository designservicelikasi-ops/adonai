//! V1 settings: validated, saved locally (`<data_dir>/v1-settings.json`), extensible.
//!
//! Every field has a default (`#[serde(default)]`): a file written by an older version keeps
//! loading when a parameter is added later. Unknown fields are refused so a typo is not
//! silently ignored.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SETTINGS_FILE: &str = "v1-settings.json";

/// What the V1 strategy is allowed to do with its decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum V1Mode {
    /// Default: decisions are computed and shown, never sent; backtests run on archived ticks.
    #[default]
    Backtest,
    /// Orders on a DEMO account only (refused if the account is not a demo account).
    Demo,
    /// Real account: locked. Never automatic; see `validate`.
    Real,
}

impl V1Mode {
    pub fn label(self) -> &'static str {
        match self {
            V1Mode::Backtest => "BACKTEST",
            V1Mode::Demo => "DÉMO",
            V1Mode::Real => "RÉEL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct V1Settings {
    /// Instrument traded by V1 (exact MT5 name).
    pub symbol: String,
    /// Observation window in seconds after the opening of the M1 candle: 5 or 10.
    pub window_s: u32,
    /// Minimum time between two entries while V1 positions are still open (minutes).
    pub reentry_min: u32,
    /// Maximum V1 positions open at the same time, counted on the account (1..=5).
    pub max_positions: u32,
    /// Fixed volume of each entry (lots).
    pub volume: f64,
    /// Take-profit distance from the entry price (points). No individual stop-loss.
    pub tp_points: f64,
    /// Protection: no entry when the spread is wider than this (points).
    pub max_spread_points: f64,
    /// Protection: no entry once the day's net result (realised + floating) is at or below
    /// minus this amount (account currency). Always active.
    pub max_daily_loss: f64,
    /// Protection: no entry that would bring the volume of the open V1 positions above this.
    pub max_total_volume: f64,
    /// Protection: no entry when the decision comes later than this after the end of the window
    /// (broker time), or when the tick that triggered it is older than this (engine clock).
    pub stale_ms: i64,
    /// Two consecutive ticks further apart than this are a data gap: the candles that started
    /// before the gap have an unknown opening and give no signal.
    pub max_tick_gap_s: u32,
    /// DEMO execution: the order is refused by the connector when the market price at sending
    /// is further than this from the price of the tick that triggered the decision (points).
    pub max_slippage_points: f64,
    pub mode: V1Mode,
}

impl Default for V1Settings {
    fn default() -> Self {
        V1Settings {
            symbol: "EURUSD".into(),
            window_s: 10,
            reentry_min: 10,
            max_positions: 5,
            volume: 0.01,
            tp_points: 100.0,
            max_spread_points: 30.0,
            max_daily_loss: 50.0,
            max_total_volume: 0.05,
            stale_ms: 5_000,
            max_tick_gap_s: 60,
            max_slippage_points: 20.0,
            mode: V1Mode::Backtest,
        }
    }
}

fn finite_in(v: f64, lo: f64, hi: f64) -> bool {
    v.is_finite() && v >= lo && v <= hi
}

impl V1Settings {
    pub fn window_ms(&self) -> i64 {
        self.window_s as i64 * 1_000
    }

    pub fn reentry_ms(&self) -> i64 {
        self.reentry_min as i64 * 60_000
    }

    /// Every error found, in French (empty = valid).
    pub fn problems(&self) -> Vec<String> {
        let mut e = Vec::new();
        let sym = self.symbol.trim();
        if sym.is_empty() || sym.len() > 20 || sym != self.symbol || sym.chars().any(|c| c.is_control() || c == '"') {
            e.push("symbole invalide (1 à 20 caractères, sans espace autour)".into());
        }
        if self.window_s != 5 && self.window_s != 10 {
            e.push("fenêtre d'observation : 5 ou 10 secondes".into());
        }
        if !(1..=240).contains(&self.reentry_min) {
            e.push("délai avant nouvelle entrée : 1 à 240 minutes".into());
        }
        if !(1..=5).contains(&self.max_positions) {
            e.push("positions simultanées : 1 à 5".into());
        }
        if !finite_in(self.volume, 0.01, 100.0) {
            e.push("volume : 0,01 à 100 lots".into());
        }
        if !finite_in(self.tp_points, 1.0, 100_000.0) {
            e.push("take-profit : 1 à 100 000 points".into());
        }
        if !finite_in(self.max_spread_points, 0.1, 10_000.0) {
            e.push("spread maximal : 0,1 à 10 000 points".into());
        }
        if !finite_in(self.max_daily_loss, 0.01, 1_000_000_000.0) {
            e.push("perte maximale du jour : montant positif obligatoire (la protection ne peut pas être retirée)".into());
        }
        if !finite_in(self.max_total_volume, 0.01, 500.0) {
            e.push("volume total maximal : 0,01 à 500 lots".into());
        } else if self.volume.is_finite() && self.max_total_volume + 1e-9 < self.volume {
            e.push("volume total maximal inférieur au volume d'une entrée".into());
        }
        if !(1_000..=30_000).contains(&self.stale_ms) {
            e.push("données périmées : 1 000 à 30 000 ms".into());
        }
        if !(5..=600).contains(&self.max_tick_gap_s) {
            e.push("trou de données : 5 à 600 secondes entre deux ticks".into());
        }
        if !finite_in(self.max_slippage_points, 0.0, 10_000.0) {
            e.push("glissement maximal : 0 à 10 000 points".into());
        }
        if self.mode == V1Mode::Real {
            e.push("mode RÉEL verrouillé : il ne s'active que par une confirmation explicite liée au compte (non disponible dans cette version)".into());
        }
        e
    }

    pub fn validate(&self) -> Result<(), String> {
        let p = self.problems();
        if p.is_empty() {
            Ok(())
        } else {
            Err(p.join(" ; "))
        }
    }

    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join(SETTINGS_FILE)
    }

    /// Reads the saved settings. `Ok(None)` when no file was ever saved; an error (unreadable,
    /// malformed or invalid file) is reported and nothing is guessed.
    pub fn load(data_dir: &Path) -> Result<Option<V1Settings>, String> {
        let p = Self::path(data_dir);
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{} illisible : {e}", p.display())),
        };
        let s: V1Settings = serde_json::from_str(&text).map_err(|e| format!("{} mal formé : {e}", p.display()))?;
        s.validate().map_err(|e| format!("{} refusé : {e}", p.display()))?;
        Ok(Some(s))
    }

    /// Validates then writes atomically (temporary file + rename).
    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        self.validate()?;
        write_atomic(&Self::path(data_dir), &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{} : {e}", dir.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{} : {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{} : {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aegis-v1-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn defaults_follow_the_directive() {
        let s = V1Settings::default();
        assert_eq!(s.window_s, 10);
        assert_eq!(s.reentry_min, 10);
        assert_eq!(s.max_positions, 5);
        assert_eq!(s.mode, V1Mode::Backtest);
        assert!(s.validate().is_ok(), "{:?}", s.problems());
    }

    #[test]
    fn invalid_values_are_refused_with_a_reason() {
        let mut s = V1Settings { window_s: 7, ..Default::default() };
        assert!(s.validate().unwrap_err().contains("5 ou 10"));
        s.window_s = 5;
        assert!(s.validate().is_ok());
        for bad in [
            V1Settings { max_positions: 6, ..Default::default() },
            V1Settings { max_positions: 0, ..Default::default() },
            V1Settings { volume: 0.0, ..Default::default() },
            V1Settings { volume: f64::NAN, ..Default::default() },
            V1Settings { tp_points: 0.0, ..Default::default() },
            V1Settings { max_daily_loss: 0.0, ..Default::default() },
            V1Settings { max_total_volume: 0.005, ..Default::default() },
            V1Settings { volume: 0.1, max_total_volume: 0.05, ..Default::default() },
            V1Settings { symbol: " EURUSD".into(), ..Default::default() },
            V1Settings { symbol: String::new(), ..Default::default() },
            V1Settings { reentry_min: 0, ..Default::default() },
            V1Settings { stale_ms: 10, ..Default::default() },
            V1Settings { max_tick_gap_s: 1, ..Default::default() },
            V1Settings { mode: V1Mode::Real, ..Default::default() },
        ] {
            assert!(bad.validate().is_err(), "accepté à tort : {bad:?}");
        }
    }

    #[test]
    fn saved_settings_are_read_back_and_an_invalid_file_is_refused() {
        let d = dir("persist");
        assert_eq!(V1Settings::load(&d).unwrap(), None);
        let s = V1Settings { window_s: 5, tp_points: 80.0, volume: 0.02, max_total_volume: 0.1, ..Default::default() };
        s.save(&d).unwrap();
        assert_eq!(V1Settings::load(&d).unwrap(), Some(s.clone()));
        // An invalid value is never written.
        assert!(V1Settings { window_s: 30, ..s.clone() }.save(&d).is_err());
        assert_eq!(V1Settings::load(&d).unwrap(), Some(s));
        // An older file without the newer fields loads with their defaults.
        std::fs::write(V1Settings::path(&d), r#"{"symbol":"GBPUSD","window_s":5}"#).unwrap();
        let old = V1Settings::load(&d).unwrap().unwrap();
        assert_eq!((old.symbol.as_str(), old.window_s, old.max_positions), ("GBPUSD", 5, 5));
        // A hand-edited invalid or unknown field is reported, not guessed.
        std::fs::write(V1Settings::path(&d), r#"{"window_s":30}"#).unwrap();
        assert!(V1Settings::load(&d).unwrap_err().contains("5 ou 10"));
        std::fs::write(V1Settings::path(&d), r#"{"windw_s":5}"#).unwrap();
        assert!(V1Settings::load(&d).is_err());
        std::fs::write(V1Settings::path(&d), "{").unwrap();
        assert!(V1Settings::load(&d).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
