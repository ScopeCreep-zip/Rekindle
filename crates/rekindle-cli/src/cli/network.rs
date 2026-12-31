//! Node lifecycle and network CLI types.

use clap::Subcommand;

/// Transport node lifecycle subcommands.
#[derive(Subcommand)]
pub enum NodeCmd {
    /// Start `rekindled`, the backend host.
    Start {
        /// Run it in this terminal instead of detached.
        #[arg(long)]
        foreground: bool,
    },

    /// Graceful shutdown.
    Stop,

    /// Stop + start.
    Restart,

    /// Go back onto the network after a detach.
    Attach,

    /// Leave the network and keep the node running.
    Detach,
}

/// Network status and peer management subcommands.
#[derive(Subcommand)]
pub enum NetworkCmd {
    /// Connection state, route health, peer count.
    Status,

    /// List known peers with circuit breaker state.
    Peers,
}
