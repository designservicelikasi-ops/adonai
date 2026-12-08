//! AEGIS CORE — the engine: lifecycle, configuration, orchestration of every
//! module, supervision, and the bridge to the trading terminal.

pub mod autonomy;
mod balance;
mod brain;
mod bridge;
mod command;
pub mod collect;
pub mod v1;
pub mod config;
mod decide;
mod engine;
mod guardian;
mod intel;
pub mod learning;
pub mod latency;
pub mod performance;
mod shadowlink;
pub mod ops;
pub mod logging;
mod positions;
pub mod preset;
pub mod portfolio;
pub mod recovery;
pub mod scanner;
pub mod studio;
pub mod assistant;
pub mod profiles;
pub mod tickflow;
pub mod newsintel;
pub mod view;

pub use command::{Command, Reply, LIVE_CONFIRMATION_PHRASE};
pub use config::{resolve_api_token, resolve_shared_key, EngineConfig};
pub use engine::{start, EngineHandle};
pub use preset::{connector_preset, encode_set_file, PRESET_FILE_NAME};
pub use view::EngineView;
