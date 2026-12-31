//! Why a frontend could not get an answer from the daemon.

use std::path::PathBuf;

/// A failure between a frontend and `rekindled`.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// Nothing serves the daemon socket: there is none, or the one there was
    /// left by a daemon that ended without removing it.
    #[error("daemon not running (nothing answers at {})", socket.display())]
    NotRunning { socket: PathBuf },
    /// The `rekindled` this frontend starts is of another build. None is
    /// left running, so the way out is the files, not a process.
    #[error(
        "incompatible installed service {}: client [{client}]; service [{host}]; install matching binaries",
        daemon.display()
    )]
    StaleDaemon {
        daemon: PathBuf,
        client: String,
        host: String,
    },
    /// The bus was found but the connection failed.
    #[error("cannot connect to the daemon: {0}")]
    Connect(String),
    /// This frontend and the host were built from different protocol
    /// sources (plan D3.2); terminal, shown as is.
    #[error(
        "incompatible service: client [{client}]; service [{host}]; restart with matching binaries"
    )]
    BuildMismatch { client: String, host: String },
    /// The host's intent gate holds the request (plan D3.3): render the
    /// review and commit it with the proof it asks for.
    #[error("{:?} needs confirmation", .0.kind)]
    IntentRequired(Box<rekindle_types::intent::IntentReview>),
    /// The daemon did not answer in time.
    #[error("no response from the daemon within {secs}s")]
    Timeout { secs: u64 },
    /// The connection dropped mid-request.
    #[error("daemon connection lost while waiting for {request}")]
    ConnectionLost { request: &'static str },
    /// The daemon answered with an error.
    #[error("daemon ({code}): {message}")]
    Daemon {
        code: u32,
        message: String,
        /// What the daemon says to do about it.
        remediation: Option<String>,
    },
    /// The daemon answered something the protocol does not allow here.
    #[error("protocol violation: {0}")]
    Protocol(&'static str),
    /// `rekindled` could not be started, or did not come up.
    #[error("{0}")]
    Spawn(String),
    /// The log file cannot be set up.
    #[error("logging: {0}")]
    Log(String),
    /// The config file cannot be loaded.
    #[error(transparent)]
    ConfigLayers(#[from] rekindle_utils::config_layers::LayerError),
    /// The config file loaded but holds an invalid value.
    #[error("config: {0}")]
    Config(#[from] rekindle_types::config::user::ConfigError),
    /// Any other bus failure.
    #[error(transparent)]
    Ipc(rekindle_ipc::IpcError),
}
