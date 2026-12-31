//! Lua executes only in a token-free CLI worker, never inside the key-holding Host.

use std::process::Stdio;
use std::rc::Rc;
use std::sync::Arc;

use mlua::{Function, HookTriggers, Lua, LuaSerdeExt, MultiValue, Table, Value, VmState};
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::api;
use rekindle_types::subscription_events::{StreamFrame, SubscriptionFilter};
use tokio::sync::mpsc;

use crate::cli::ScriptArgs;
use crate::{output, watch};
use exec::Programs;
use runtime::Runtime;

mod actions;
mod errors;
mod exec;
mod json;
mod runtime;
mod signals;

/// The longest line a script logs, in characters.
const MAX_LOG_LINE: usize = 4096;
/// How long a script gets to end when it is told to.
const TO_END: std::time::Duration = std::time::Duration::from_secs(3);
/// How many of its steps a script takes between two looks at whether to end.
const STEPS_PER_LOOK: u32 = 100_000;

fn worker_command(
    executable: &std::path::Path,
    args: &ScriptArgs,
    agent: &str,
) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(executable);
    command
        .args(["--agent", agent, "--no-input", "do", "--worker"])
        .arg(&args.file)
        .arg("--")
        .args(&args.args)
        .env_remove("OSC7577_TOKEN")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    command
}

/// Run a script to its end; the code it exits with.
///
/// # Errors
/// It could not run, or it failed.
pub async fn run(args: &ScriptArgs, agent: Option<&str>) -> anyhow::Result<i32> {
    let agent = agent.ok_or_else(|| {
        anyhow::anyhow!("Lua requires --agent with a registered scoped credential")
    })?;
    // Validate before launching anything and never select the human credential.
    rekindle_client::client::agent_key_name(agent)?;
    if !args.worker {
        let worker = worker_command(&std::env::current_exe()?, args, agent).spawn()?;
        // The worker said itself why it failed.
        return supervised(worker).await;
    }
    anyhow::ensure!(
        std::env::var_os("OSC7577_TOKEN").is_none(),
        "Lua worker must not inherit a resume token"
    );
    let source = tokio::fs::read(&args.file).await?;
    let name = args.file.display().to_string();
    let client = Rc::new(DaemonClient::connect_agent(agent).await?);
    let result = evaluate(&source, &name, &args.args, Rc::clone(&client)).await;
    match Rc::try_unwrap(client) {
        Ok(client) => client.shutdown().await,
        Err(_) => anyhow::bail!("Lua runtime retained its connection after exit"),
    }
    result.map(i32::from)
}

/// The code `worker` ends with. Told to end, this tells the worker the same
/// and waits for it, so that it can end what its script started.
async fn supervised(mut worker: tokio::process::Child) -> anyhow::Result<i32> {
    let told = tokio::select! {
        ended = worker.wait() => {
            return ended?
                .code()
                .ok_or_else(|| anyhow::anyhow!("the script was ended by a signal"));
        }
        told = signals::told_to_end() => told?,
    };
    #[cfg(unix)]
    if let Some(worker) = worker.id() {
        signals::send(worker, told.signal());
    }
    if tokio::time::timeout(TO_END, worker.wait()).await.is_err() {
        worker.start_kill()?;
        worker.wait().await?;
    }
    Ok(told.code().into())
}

async fn evaluate(
    source: &[u8],
    name: &str,
    args: &[String],
    client: Rc<DaemonClient>,
) -> anyhow::Result<u8> {
    let runtime = Rc::new(Runtime::default());
    // From the start, so that a script can wait for what its own calls do.
    let events = match watch::subscribe(&client, vec![SubscriptionFilter::all()]).await {
        Ok(events) => Some(events),
        Err(why) => {
            runtime.refuse(why.to_string());
            None
        }
    };
    let lua = Lua::new();
    lua.set_memory_limit(64 * 1024 * 1024)?;
    errors::install(&lua)?;
    let global = lua.create_table()?;
    global.set("args", lua.to_value(args)?)?;
    global.set("version", api::API_VERSION)?;
    global.set("json", json::install(&lua)?)?;
    let programs = Rc::new(Programs::default());
    global.set("exec", exec::install(&lua, &programs)?)?;
    global.set("log", lua.create_function(|_, args| log(&args))?)?;
    global.set(
        "sleep",
        lua.create_async_function(|_, seconds: f64| async move {
            tokio::time::sleep(runtime::duration(seconds)?).await;
            Ok(())
        })?,
    )?;
    runtime.install(&lua, &global)?;
    let (asked, clock) = (Rc::clone(&runtime), Rc::clone(&client));
    global.set(
        "outcome",
        lua.create_async_function(move |lua, review: Table| {
            let (runtime, now_ms) = (Rc::clone(&asked), clock.now_ms());
            async move { runtime.outcome(&lua, &review, now_ms).await }
        })?,
    )?;
    let call = catalogue(&lua, &global, client)?;
    actions::install(&lua, &global, &runtime, call)?;
    let blocked = lua.create_function(|_, _: MultiValue| -> mlua::Result<()> {
        Err(mlua::Error::runtime("use rekindle.exec to run a program"))
    })?;
    lua.globals()
        .get::<Table>("os")?
        .set("execute", blocked.clone())?;
    lua.globals().get::<Table>("io")?.set("popen", blocked)?;
    lua.globals().set("rekindle", global)?;
    // What it started ends with it, however it ends: a script that never waits
    // is stopped between two of its steps.
    let ending = Arc::new(signals::Ending::default());
    signals::listen(Arc::clone(&ending))?;
    let watched = Arc::clone(&ending);
    lua.set_global_hook(
        HookTriggers::new().every_nth_instruction(STEPS_PER_LOOK),
        move |_, _| match watched.told() {
            Some(_) => Err(mlua::Error::runtime("the script was told to end")),
            None => Ok(VmState::Continue),
        },
    )?;
    let played = tokio::select! {
        played = play(&lua, &runtime, source, name, events) => played,
        never = programs.run() => match never {},
        told = ending.wait() => Ok(told.code()),
    };
    ending.told().map_or(played, |told| Ok(told.code()))
}

/// Run `source` to its end; the code it stopped with, or 0.
///
/// # Errors
/// It failed, or the events it hears ended.
async fn play(
    lua: &Lua,
    runtime: &Runtime,
    source: &[u8],
    name: &str,
    events: Option<mpsc::Receiver<StreamFrame>>,
) -> anyhow::Result<u8> {
    let main = lua
        .load(source)
        .set_name(format!("@{name}"))
        .into_function()?;
    tokio::select! {
        biased;
        code = runtime.stopped() => Ok(code),
        ended = runtime.listen(events) => Err(ended),
        ran = runtime.run(lua, main) => Ok(ran.map(|()| 0)?),
    }
}

/// Every action of the interface, as `rekindle.call`, which this returns, and
/// by its own name.
fn catalogue(lua: &Lua, global: &Table, client: Rc<DaemonClient>) -> anyhow::Result<Function> {
    let call = lua.create_async_function(move |lua, (name, args): (String, Option<Table>)| {
        let client = Rc::clone(&client);
        async move { request(&lua, &client, &name, args).await }
    })?;
    global.set("call", call.clone())?;
    for action in api::actions() {
        let (namespace, member) = action
            .name
            .split_once('.')
            .ok_or_else(|| anyhow::anyhow!("invalid public method name"))?;
        let table = if let Some(table) = global.get::<Option<Table>>(namespace)? {
            table
        } else {
            let table = lua.create_table()?;
            global.set(namespace, table.clone())?;
            table
        };
        table.set(member, call.bind(action.name.as_str())?)?;
    }
    Ok(call)
}

/// What the Host answers. What it does not do is nil and why; and for what
/// it holds, the review, which `rekindle.outcome` waits for.
async fn request(
    lua: &Lua,
    client: &DaemonClient,
    name: &str,
    args: Option<Table>,
) -> mlua::Result<(Value, Option<String>, Value)> {
    let input = match args {
        Some(args) => {
            let args = json::to_json(lua, Value::Table(args))?;
            Some(zeroize::Zeroizing::new(args.to_string()))
        }
        None => None,
    };
    let request = api::request(name, input.as_ref().map(|text| text.as_str()))
        .map_err(mlua::Error::external)?;
    match client.request_ok(request).await {
        Ok(value) => Ok((json::from_json(lua, value)?, None, Value::Nil)),
        Err(error) => {
            let why = Some(error.to_string());
            let ClientError::IntentRequired(review) = error else {
                return Ok((Value::Nil, why, Value::Nil));
            };
            let review = serde_json::to_value(review).map_err(mlua::Error::external)?;
            let waits = "this waits for the person to review it on a client of theirs";
            Ok((
                Value::Nil,
                Some(waits.to_owned()),
                json::from_json(lua, review)?,
            ))
        }
    }
}

/// `rekindle.log([level, ]message, …)`.
fn log(args: &MultiValue) -> mlua::Result<()> {
    let words = args
        .iter()
        .map(Value::to_string)
        .collect::<mlua::Result<Vec<_>>>()?;
    let level = words.first().filter(|_| words.len() > 1);
    let level = level.and_then(|level| match level.as_str() {
        "debug" => Some("DEBUG"),
        "info" => Some("INFO"),
        "warn" => Some("WARN"),
        "error" => Some("ERROR"),
        _ => None,
    });
    let message = words.get(usize::from(level.is_some())..).unwrap_or(&[]);
    say(level.unwrap_or("INFO"), &message.join("\t"));
    Ok(())
}

/// Print a line of the script's own, apart from what it prints as its
/// result.
fn say(level: &str, message: &str) {
    output::format::eprint_line(&line(level, message));
}

/// One line, however `message` is broken up. A script passes on what others
/// wrote, so nothing in it can command the terminal.
fn line(level: &str, message: &str) -> String {
    let mut line = format!("{level} ");
    for letter in rekindle_utils::text::prefix(message, MAX_LOG_LINE).chars() {
        if letter.is_control() && letter != '\t' {
            line.extend(letter.escape_default());
        } else {
            line.push(letter);
        }
    }
    let more = message.chars().skip(MAX_LOG_LINE).count();
    if more > 0 {
        line.extend(["… (", &more.to_string(), " more characters)"]);
    }
    line
}

#[cfg(test)]
#[path = "script_tests.rs"]
mod tests;
