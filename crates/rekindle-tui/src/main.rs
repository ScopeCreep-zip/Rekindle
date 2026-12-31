//! `rekindle-tui`: Rekindle in a terminal. It attaches to one of the user's
//! sessions, which the Host keeps, and draws it. Closing the terminal ends
//! nothing.

#![forbid(unsafe_code)]
// Byte-index string slicing panics inside a multi-byte character.
#![deny(clippy::string_slice)]

mod app;
mod frames;
mod input;
mod jobs;
mod login;
mod overlay;
mod pane;
mod shell;
mod store;
mod view;
mod words;

// What the library holds, under the names the modules here use.
use rekindle_tui::{a11y, content, motion, scroll, term, text, tokens};

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use rekindle_client::attach::Connector;
use rekindle_client::spawn::{connect_or_spawn, OtherBuild, SpawnOpts};
use rekindle_workspace::session::SessionId;

#[derive(Debug, Parser)]
#[command(name = "rekindle-tui", version, about = "Rekindle in a terminal")]
#[command(long_version = rekindle_ipc::build_identity::LONG_VERSION)]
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
        term::restore();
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
    let spawn = Arc::new(SpawnOpts::beside_current_exe()?);
    let connect: Connector = Arc::new(move |_| {
        let spawn = Arc::clone(&spawn);
        // The TUI obtains confirmation before replacing a running service.
        Box::pin(async move { connect_or_spawn(&spawn, OtherBuild::Leave).await })
    });
    // The terminal is asked what it can do before anything is drawn, and
    // the theme is resolved for what it said.
    let mut terminal = term::Session::open(term::Options {
        mouse: config.mouse,
        command: std::env::args_os()
            .next()
            .and_then(|started_as| term::command(&started_as, args.config.as_deref())),
    })?;
    let caps = terminal.caps();
    let depth = caps.depth.value().unwrap_or(tokens::Depth::NoColour);
    let glyphs = match caps.unicode.value() {
        Some(false) => tokens::Glyphs::ASCII,
        Some(true) | None => tokens::Glyphs::UNICODE,
    };
    // A theme that is refused is said after the terminal is itself again.
    let theme = match tokens::Theme::load(&config.theme, depth, glyphs) {
        Ok(theme) => theme,
        Err(refused) => {
            drop(terminal);
            anyhow::bail!("theme {}: {refused}", config.theme);
        }
    };
    // A theme that leaves its ground to the terminal is solved for the
    // colours the terminal said it has.
    let theme = match terminal.caps().colours.value() {
        Some((text, ground)) => theme.on_terminal(text, ground).unwrap_or(theme),
        None => theme,
    };
    let theme = theme.with_chrome(config.chrome);
    let input = terminal.events()?;
    let mut app = app::App::new(config, args.session, connect, theme);
    app.config_path(args.config);
    app.run(&mut terminal, input).await
}
