//! AEGIS V1 — the simple M1/M2 strategy, as written in the directive « AEGIS V1 ».
//!
//! - [`settings`]: validated parameters, saved locally.
//! - [`signal`]: candles built from the ticks, one evaluation per M1 minute at the end of the
//!   5 or 10 s observation window; green+green = BUY, red+red = SELL, anything else = nothing.
//! - [`entry`]: entry rules (first entry, new entry after 10 min with agreement, 5 positions
//!   counted on the account, global protections, anti-duplicate order id).
//! - [`state`]: what survives a restart.
//!
//! Pure logic: the same code runs on live ticks (engine) and on archived ticks (backtest).
//! It never sends an order by itself.

pub mod backtest;
pub mod entry;
pub mod settings;
pub mod signal;
pub mod state;

pub use entry::{cid_for, decide, is_v1, Decision, Facts, V1Position, Verdict};
pub use settings::{V1Mode, V1Settings};
pub use signal::{Color, Evaluation, LiveCandles, Outcome, SignalEngine};
pub use state::V1State;
