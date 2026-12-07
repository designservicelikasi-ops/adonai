//! AEGIS TICK-FIRST — the real-time core of AEGIS 3.0.
//!
//! Every module here is pure (no I/O, no clock): the engine feeds ticks and reads
//! results, the backtester replays stored ticks through the very same code.
//!
//! ```text
//! raw tick → sequencer (validation, duplicates, order, gaps)
//!          → features (multi-window microstructure, adaptive)
//!          → strategies (10 tick strategies, each explained)
//!          → fusion (votes, contradictions, multi-timeframe context, news, costs)
//!          → BUY / SELL / WAIT
//! open position → exit intelligence (HOLD / SECURE / CLOSE / EMERGENCY CLOSE)
//! closed trade → experience memory → fast learning (champion / challengers)
//! ```
//!
//! Nothing in this crate turns a feature into a "winning probability": a probability
//! only comes from [`learn`] once a model has been validated out of sample.

pub mod backtest;
pub mod color;
pub mod exit;
pub mod features;
pub mod fusion;
pub mod indic;
pub mod learn;
pub mod named;
pub mod nl;
pub mod rules;
pub mod sequencer;
pub mod strategies;

use aegis_types::TimestampMs;
use serde::{Deserialize, Serialize};

pub use exit::{ExitAction, ExitConfig, ExitDecision, PositionState};
pub use features::{FeatureConfig, TickFeatures, TickWindows, WindowFeatures};
pub use fusion::{Decision, DecisionAction, FusionConfig, MarketContext};
pub use sequencer::{SeqOutcome, SequencerConfig, SequencerStats, TickSequencer};
pub use strategies::{default_tick_strategies, TickSignal, TickStrategy};

/// MQL5 `MqlTick.flags` bits.
pub mod flags {
    pub const BID: u32 = 2;
    pub const ASK: u32 = 4;
    pub const LAST: u32 = 8;
    pub const VOLUME: u32 = 16;
    pub const BUY: u32 = 32;
    pub const SELL: u32 = 64;
}

/// Where a tick came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TickSource {
    /// Streamed by the connector as it happened.
    #[default]
    Live,
    /// Re-read from the terminal (`CopyTicksRange`) to fill a gap.
    Recovered,
    /// Replayed from the tick archive (backtest, learning).
    Archive,
    /// Produced by the simulator (never used as evidence with a real broker).
    Simulated,
}

/// Quality verdict attached to each accepted tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TickQuality {
    #[default]
    Ok,
    /// Accepted but suspicious (price jump far beyond recent micro-volatility, abnormal spread).
    /// Stored, displayed, never used to trigger an entry.
    Suspect,
    /// First tick after an interruption: window statistics restart from here.
    AfterGap,
}

/// A tick with everything the terminal can tell about it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RichTick {
    /// Broker time converted to UTC, ms (`MqlTick.time_msc` minus the server offset).
    pub ts_ms: TimestampMs,
    /// Engine receive time, ms (engine clock). Equal to `ts_ms` in replays.
    pub recv_ms: TimestampMs,
    pub bid: f64,
    pub ask: f64,
    /// Last deal price (0 on most FX feeds).
    #[serde(default)]
    pub last: f64,
    /// Real volume when the feed has it (0 on most FX feeds).
    #[serde(default)]
    pub volume: f64,
    /// MQL5 tick flags (see [`flags`]).
    #[serde(default)]
    pub flags: u32,
    /// Connector sequence number per symbol (0 = not provided).
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub source: TickSource,
    #[serde(default)]
    pub quality: TickQuality,
}

impl RichTick {
    pub fn basic(ts_ms: TimestampMs, bid: f64, ask: f64) -> RichTick {
        RichTick { ts_ms, recv_ms: ts_ms, bid, ask, last: 0.0, volume: 0.0, flags: flags::BID | flags::ASK, seq: 0, source: TickSource::Live, quality: TickQuality::Ok }
    }
    pub fn mid(&self) -> f64 {
        (self.bid + self.ask) / 2.0
    }
    pub fn spread(&self) -> f64 {
        self.ask - self.bid
    }
    /// Receive delay (engine clock minus broker clock), ms. Meaningful only for live ticks.
    pub fn delay_ms(&self) -> i64 {
        self.recv_ms - self.ts_ms
    }
    pub fn to_tick(&self) -> aegis_types::Tick {
        aegis_types::Tick { ts_ms: self.ts_ms, bid: self.bid, ask: self.ask }
    }
}
