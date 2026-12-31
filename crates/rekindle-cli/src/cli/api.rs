//! Versioned machine interface, always JSON and never interactive.

use std::path::PathBuf;

use clap::{Args, Subcommand};

#[derive(Args)]
pub struct ApiArgs {
    /// The version of the interface the caller was written for.
    #[arg(long, default_value_t = rekindle_ipc::api::API_VERSION)]
    pub version: u32,
    #[command(subcommand)]
    pub command: ApiCmd,
}

#[derive(Subcommand)]
pub enum ApiCmd {
    /// List every method with the fields it takes. Needs no daemon.
    List,
    /// Show one method. Needs no daemon.
    Describe { method: String },
    /// Call one method and print its answer. A review is printed, not run.
    /// With --agent it waits for the person, who is shown it on a client of
    /// theirs; without, a session answers its own with host.intent_commit.
    Call {
        method: String,
        /// A file with the method's fields as a JSON object, or - for stdin.
        /// They are never read from the command line, where every process
        /// on this machine could see them.
        #[arg(long, value_name = "PATH")]
        input: Option<PathBuf>,
    },
    /// Print every event as a line of JSON until interrupted.
    Events,
    /// Answer the calls read from stdin over one connection, for a script
    /// that stays. The line {"id": 1, "method": "...", "input": {...}} is
    /// answered by one with the same id and "result" or "error".
    Session {
        /// Print every event too, as {"cursor": ..., "event": ...}.
        #[arg(long)]
        events: bool,
    },
}
