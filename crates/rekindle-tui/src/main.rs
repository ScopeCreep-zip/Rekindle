//! `rekindle-tui`: Rekindle in a terminal. It attaches to one of the user's
//! sessions, which the Host keeps, and draws it. Closing the terminal ends
//! nothing.

#![forbid(unsafe_code)]
// Byte-index string slicing panics inside a multi-byte character.
#![deny(clippy::string_slice)]

mod app;
mod colour_depth;
mod frames;
mod input;
mod jobs;
mod login;
mod overlay;
mod pane;
mod shell;
mod store;
mod terminal;
mod text;
mod theme;
mod view;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use crossterm::event::EventStream;
use rekindle_client::attach::Connector;
use rekindle_client::spawn::{connect_or_spawn, SpawnOpts};
use rekindle_workspace::session::SessionId;

#[derive(Debug, Parser)]
#[command(name = "rekindle-tui", version, about = "Rekindle in a terminal")]
struct Args {
    /// Read this config file after every other layer.
    #[arg(long)]
    config: Option<PathBuf>,
    /// The id of the session to attach to; the first one when left out.
    #[arg(long, value_parser = session)]
    session: Option<SessionId>,
}

fn session(text: &str) -> Result<SessionId, String> {
    SessionId::try_from(text.to_owned()).map_err(|error| error.to_string())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let (panic_hook, eyre_hook) = color_eyre::config::HookBuilder::default().into_hooks();
    if let Err(e) = eyre_hook.install() {
        return fail(&anyhow::anyhow!("color-eyre install failed: {e}"));
    }
    // A panic is printed scrubbed, on a terminal that is itself again.
    rekindle_utils::log_scrub::install_panic_hook_with(move |info| {
        terminal::restore();
        panic_hook.panic_report(info).to_string()
    });
    let args = Args::parse();
    let _log = match rekindle_client::log::init("rekindle-tui.log") {
        Ok(guard) => guard,
        Err(e) => return fail(&e.into()),
    };
    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

/// Report a fatal error on stderr. The terminal is restored by then.
fn fail(error: &anyhow::Error) -> ExitCode {
    // A closed stderr leaves nothing else to report to.
    let _ = writeln!(std::io::stderr(), "rekindle-tui: {error:#}");
    ExitCode::FAILURE
}

async fn run(args: Args) -> anyhow::Result<()> {
    if std::env::var("TERM").is_ok_and(|term| term == "dumb") {
        anyhow::bail!(concat!(
            "this needs an interactive terminal, and TERM is dumb. ",
            "Use the commands instead, such as ",
            rekindle_client::cli_cmd!("status")
        ));
    }
    let config = rekindle_client::config::load(args.config.as_deref())?.tui;
    let theme = theme::ThemeManager::load(&config.theme)?;
    let spawn = Arc::new(SpawnOpts::beside_current_exe()?);
    let connect: Connector = Arc::new(move || {
        let spawn = Arc::clone(&spawn);
        Box::pin(async move { connect_or_spawn(&spawn).await })
    });
    let mut terminal = terminal::Terminal::enter(config.mouse)?;
    let mut app = app::App::new(config, args.session, connect, theme);
    app.run(&mut terminal, EventStream::new()).await
}
