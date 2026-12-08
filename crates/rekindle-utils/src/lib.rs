pub mod hash;
pub mod idle;
pub mod random;
pub mod text;
pub mod time;

#[cfg(target_os = "linux")]
pub mod process_limits;

#[cfg(feature = "retry")]
pub mod retry;

#[cfg(feature = "log-scrub")]
pub mod log_scrub;

#[cfg(feature = "test-support")]
pub mod log_capture;

#[cfg(feature = "config")]
pub mod config_layers;

#[cfg(feature = "paths")]
pub mod paths;

// Re-export at crate root for convenience: `rekindle_utils::timestamp_ms()`
pub use hash::blake3_hex;
pub use idle::IdleSource;
pub use random::{OsRandom, RandomSource};
pub use time::{
    timestamp_ms, timestamp_ms_i64, timestamp_secs, timestamp_secs_i64, Clock, SystemClock,
};
