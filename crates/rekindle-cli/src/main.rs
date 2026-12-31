#![recursion_limit = "512"]
//! `rekindle`, the command-line frontend.
//!
//! A client of `rekindled` like every frontend (ADR 0010): each command
//! sends an `IpcRequest` over the Noise IK bus and renders the response.
//! The interactive terminal UI is the separate `rekindle-tui`.

#![forbid(unsafe_code)]
#![deny(clippy::print_stdout)]
// Byte-index string slicing panics inside a multi-byte character; cut with
// `rekindle_utils::text::{prefix, abbreviate}` instead (plan C2).
#![deny(clippy::string_slice)]

#[cfg(all(feature = "webdriver-test", not(debug_assertions)))]
compile_error!("the webdriver-test feature is for debug builds only");

mod agent;
mod api;
mod api_session;
mod cli;
mod config;
mod error;
mod helpers;
mod output;
mod script;
mod watch;

mod channel;
mod channel_message;
mod channel_overwrite;
mod community;
mod community_ref;
mod community_watch;
mod dm;
mod factors;
mod friend_ref;
mod friends;
mod governance;
mod group_calls;
mod group_dm;
mod history_page;
mod identity;
mod infoview;
mod keys;
mod network;
mod presence;
mod skin;
mod transfer;
mod voice;

use clap::{CommandFactory, Parser};
use owo_colors::OwoColorize;

use cli::{Cli, Command};
use output::OutputMode;
use rekindle_client::spawn::{self, SpawnOpts, Started};
use rekindle_client::DaemonClient;
use rekindle_ipc::protocol::node;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    rekindle_utils::log_scrub::install_panic_hook();
    let cli = Cli::parse();
    if let Some(Command::Api(args)) = &cli.command {
        std::process::exit(api::run(args, cli.agent.as_deref()).await);
    }
    let _log = match rekindle_client::log::init("rekindle.log") {
        Ok(guard) => Some(guard),
        Err(e) => {
            output::format::eprint_line(&format!("error: {e}"));
            std::process::exit(1);
        }
    };

    let is_structured = matches!(cli.format.as_deref(), Some("json" | "jsonl"));
    output::format::set_quiet(cli.quiet || is_structured);
    output::color::set_no_color(cli.no_color);
    helpers::set_no_input(cli.no_input);

    let mode = OutputMode::detect(cli.format.as_deref(), cli.script);
    helpers::set_proof_flags(cli.yes, cli.confirm.clone(), mode.is_structured());

    if let Err(e) = run(cli, mode).await {
        let code = error::exit_code(&e);
        // Scripts reading JSON get the error on the same stream they parse.
        if mode.is_structured()
            && output::format::print_structured(&error::to_json(&e), mode).is_ok()
        {
            std::process::exit(code);
        }
        if mode.use_color() {
            output::format::eprint_line(&format!("{}: {e:#}", "error".red().bold()));
        } else {
            output::format::eprint_line(&format!("error: {e:#}"));
        }
        if let Some(hint) = error::remediation(&e) {
            output::format::eprint_line(&format!("  {hint}"));
        }
        std::process::exit(code);
    }
}

async fn run(cli: Cli, mode: OutputMode) -> anyhow::Result<()> {
    let Some(command) = cli.command else {
        Cli::command().print_help()?;
        return Ok(());
    };
    if let Command::Do(args) = &command {
        match script::run(args, cli.agent.as_deref()).await? {
            0 => return Ok(()),
            code => std::process::exit(code),
        }
    }
    if let Command::Agent(cli::AgentCmd::Key { name }) = &command {
        return agent::key(name, mode).await;
    }
    if let Some(name) = cli.agent.as_deref() {
        anyhow::ensure!(
            !matches!(
                command,
                Command::Node(_)
                    | Command::Unlock(_)
                    | Command::Init(_)
                    | Command::Config(_)
                    | Command::Completions { .. }
            ),
            "this command is not available with an automation credential"
        );
        let client = DaemonClient::connect_agent(name).await?;
        let result = match command {
            Command::Status(args) => network::cmd_status(&client, &args, mode).await,
            command => dispatch_command(command, &client, mode).await,
        };
        client.shutdown().await;
        return result;
    }
    match command {
        Command::Completions { shell } => {
            cli::print_completions(shell);
            Ok(())
        }
        Command::Config(cmd) => config::dispatch(&cmd, cli.config.as_deref(), mode),
        // `node start` launches `rekindled`; there is nothing to connect to yet.
        Command::Node(cli::NodeCmd::Start { foreground }) => node_start(foreground, mode).await,
        Command::Node(cli::NodeCmd::Restart) => {
            let opts = SpawnOpts::beside_current_exe()?;
            let started = spawn::restart(&opts).await?;
            let pid = match started {
                Started::Spawned { pid } => Some(pid),
                Started::AlreadyRunning => None,
            };
            if mode.is_structured() {
                output::format::print_structured(
                    &serde_json::json!({ "daemon": "running", "pid": pid }),
                    mode,
                )
            } else {
                output::format::print_text("rekindled is answering after restart.")
            }
        }
        // Status reports a stopped daemon honestly rather than starting one.
        Command::Status(args) => match DaemonClient::connect().await {
            Ok(client) => {
                let result = network::cmd_status(&client, &args, mode).await;
                client.shutdown().await;
                result
            }
            Err(rekindle_client::ClientError::NotRunning { .. }) => {
                network::cmd_status_offline(mode)
            }
            Err(e) => Err(e.into()),
        },
        // Stopping needs no daemon started first.
        Command::Node(cli::NodeCmd::Stop) => match DaemonClient::connect().await {
            Ok(client) => {
                let result = dispatch_node(cli::NodeCmd::Stop, &client, mode).await;
                client.shutdown().await;
                result
            }
            // A host of another build, or one that hangs, cannot be asked to
            // stop, and stopping it is the way out of both.
            Err(
                rekindle_client::ClientError::BuildMismatch { .. }
                | rekindle_client::ClientError::Connect(_),
            ) => {
                let pid = spawn::stop_by_signal().await?;
                if mode.is_structured() {
                    let stopped = serde_json::json!({ "daemon": "stopped", "pid": pid });
                    output::format::print_structured(&stopped, mode)
                } else {
                    output::format::print_text(&format!("rekindled stopped (pid {pid})"))
                }
            }
            Err(other) => Err(other.into()),
        },
        command => {
            // Like gpg with gpg-agent, a command that needs the daemon
            // starts it.
            let opts = SpawnOpts::beside_current_exe()?;
            let client = spawn::connect_or_spawn(&opts, spawn::OtherBuild::Replace).await?;
            let result = dispatch_command(command, &client, mode).await;
            client.shutdown().await;
            result
        }
    }
}

/// `node start`: launch `rekindled`, detached or in this terminal.
async fn node_start(foreground: bool, mode: OutputMode) -> anyhow::Result<()> {
    let opts = SpawnOpts::beside_current_exe()?;
    if foreground {
        spawn::run_foreground(&opts.daemon_path)?;
        return Ok(());
    }
    let (state, pid) = match spawn::start_detached(&opts).await? {
        Started::AlreadyRunning => ("already running", None),
        Started::Spawned { pid } => ("started", Some(pid)),
    };
    if mode.is_structured() {
        output::format::print_structured(&serde_json::json!({ "daemon": state, "pid": pid }), mode)
    } else {
        match pid {
            Some(pid) => output::format::print_text(&format!("rekindled {state} (pid {pid})")),
            None => output::format::print_text(&format!("rekindled {state}")),
        }
    }
}

async fn dispatch_node(
    cmd: cli::NodeCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    match cmd {
        cli::NodeCmd::Start { .. } => unreachable!("node start is handled before connecting"),
        cli::NodeCmd::Stop => {
            node_act(client, node::Shutdown, "Daemon shutdown initiated.", mode).await
        }
        cli::NodeCmd::Restart => unreachable!("node restart is handled before connecting"),
        cli::NodeCmd::Attach => {
            node_act(client, node::Attach, "Attaching to the network.", mode).await
        }
        cli::NodeCmd::Detach => {
            node_act(client, node::Detach, "Detaching from the network.", mode).await
        }
    }
}

/// Ask the node to do `request`, and say so when it took it.
async fn node_act<R: rekindle_ipc::protocol::Request<Answer = ()>>(
    client: &DaemonClient,
    request: R,
    done: &str,
    mode: OutputMode,
) -> anyhow::Result<()> {
    helpers::ask(client, request).await?;
    if mode.is_structured() {
        output::format::print_structured(&(), mode)
    } else {
        output::format::print_text(done)
    }
}

async fn dispatch_command(
    command: Command,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    match command {
        Command::Completions { .. }
        | Command::Config(_)
        | Command::Status(_)
        | Command::Api(_)
        | Command::Do(_) => {
            unreachable!("handled before connecting")
        }
        Command::Agent(cmd) => agent::dispatch(&cmd, client, mode).await,
        Command::Init(args) => identity::cmd_init(&args, client, mode).await,
        Command::Unlock(args) => identity::cmd_unlock(&args, client, mode).await,
        Command::Lock => identity::cmd_lock(client, mode).await,
        Command::Logout => identity::cmd_logout(client, mode).await,
        Command::Identity(cmd) => identity::dispatch(&cmd, client, mode).await,
        Command::Node(cmd) => dispatch_node(cmd, client, mode).await,
        Command::Network(cmd) => network::dispatch(&cmd, client, mode).await,
        Command::Friend(cmd) => friends::dispatch(&cmd, client, mode).await,
        Command::Dm(cmd) => dm::dispatch(&cmd, client, mode).await,
        Command::Group(cmd) => group_dm::dispatch(&cmd, client, mode).await,
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        Command::WebdriverPostSkippingLocalPermission {
            channel,
            body,
            reply_to,
        } => {
            let value = helpers::send(
                client,
                rekindle_ipc::protocol::IpcRequest::WebdriverPostSkippingLocalPermission {
                    channel,
                    body,
                    reply_to,
                },
            )
            .await?;
            output::format::print_structured(&value, mode)
        }
        Command::Community(cmd) => community::dispatch(&cmd, client, mode).await,
        Command::Channel(cmd) => channel::dispatch(&cmd, client, mode).await,
        Command::Voice(cmd) => voice::dispatch(&cmd, client, mode).await,
        Command::Key(cmd) => keys::dispatch(&cmd, client, mode).await,
        Command::Presence(cmd) => presence::dispatch(&cmd, client, mode).await,
        Command::Profile(cmd) => presence::dispatch_profile(&cmd, client, mode).await,
        Command::Settings(cmd) => presence::dispatch_settings(&cmd, client, mode).await,
        Command::Skin(cmd) => helpers::send_and_print(client, skin::request(&cmd)?, mode).await,
        Command::Transfer(cmd) => {
            helpers::send_and_print(client, transfer::request(&cmd)?, mode).await
        }
        Command::Game(cmd) => presence::dispatch_game(&cmd, client, mode).await,
        Command::Activity(cli::ActivityArgs { before, limit }) => {
            let value = helpers::send(
                client,
                rekindle_ipc::protocol::IpcRequest::from(
                    rekindle_ipc::protocol::host::ActivityList { before, limit },
                ),
            )
            .await?;
            output::format::print_structured(&value, mode)
        }
        Command::Infoview { subject } => infoview::dispatch(subject.as_ref(), client, mode).await,
        Command::Audit(cmd) => presence::dispatch_audit(&cmd, client, mode).await,
        Command::Undo { id } => presence::undo(&id, client, mode).await,
        Command::Export(cmd) => identity::dispatch_export(&cmd, client, mode).await,
        Command::Import(cmd) => identity::dispatch_import(&cmd, client, mode).await,
    }
}
