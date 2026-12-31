//! A Lua program is run in a separate CLI worker with an explicit agent key.

use clap::Args;
use std::path::PathBuf;

#[derive(Args)]
pub struct ScriptArgs {
    pub file: PathBuf,
    #[arg(last = true)]
    pub args: Vec<String>,
    #[arg(long, hide = true)]
    pub worker: bool,
}
