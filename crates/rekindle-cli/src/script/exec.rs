//! Programs a script runs: a list of arguments that no shell reads, with a
//! bound on what it keeps of the output. What a script leaves running ends
//! with it, and a program that is stopped takes along what it started.

use std::cell::RefCell;
use std::future::{poll_fn, Future};
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::time::Duration;

use mlua::{BString, Lua, Table, UserData, UserDataFields, UserDataMethods, Value};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, Notify};
use tokio::time::Instant;

use super::{runtime, say, signals};

/// What is kept of each stream; the rest is read and dropped.
const KEPT: usize = 16 * 1024 * 1024;
/// How long a program that was asked to end gets to.
const GRACE: Duration = Duration::from_secs(2);
/// How long output is still read once the program ended, for something it
/// left running can hold its streams open for good.
const TRAILING: Duration = Duration::from_millis(500);

/// What a program reads.
enum Input {
    Nothing,
    Text(BString),
    /// What the script writes to it, until it closes it.
    Open,
}

struct Order {
    argv: Vec<String>,
    cwd: Option<String>,
    /// `None` takes a variable out.
    env: Vec<(String, Option<String>)>,
    clear_env: bool,
    stdin: Input,
    timeout: Option<Duration>,
    stdout: bool,
    stderr: bool,
    /// It goes on when the script ends.
    detach: bool,
}

#[derive(Default)]
struct Kept {
    bytes: Vec<u8>,
    truncated: bool,
}

struct Finished {
    status: ExitStatus,
    stdout: Kept,
    stderr: Kept,
    timed_out: bool,
}

/// The programs a script started and did not wait for. They run while the
/// script does, on its thread, and end when this is dropped.
#[derive(Default)]
pub(super) struct Programs {
    running: RefCell<Vec<Pin<Box<dyn Future<Output = ()>>>>>,
    waker: RefCell<Option<Waker>>,
}

impl Programs {
    /// Run them. It never ends: there can always be one more.
    pub(super) async fn run(&self) -> std::convert::Infallible {
        poll_fn(|context| {
            *self.waker.borrow_mut() = Some(context.waker().clone());
            let mut running = self.running.borrow_mut();
            running.retain_mut(|program| program.as_mut().poll(context).is_pending());
            Poll::Pending
        })
        .await
    }

    fn add(&self, program: impl Future<Output = ()> + 'static) {
        self.running.borrow_mut().push(Box::pin(program));
        if let Some(waker) = self.waker.borrow_mut().take() {
            waker.wake();
        }
    }
}

/// `rekindle.exec`: called as a function, it waits; `start` does not.
pub(super) fn install(lua: &Lua, programs: &Rc<Programs>) -> mlua::Result<Table> {
    let exec = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.set(
        "__call",
        lua.create_async_function(
            |lua, (_, argv, options): (Table, Vec<String>, Option<Table>)| async move {
                let order = order(argv, options)?;
                if matches!(order.stdin, Input::Open) {
                    return Err(mlua::Error::runtime(
                        "only a program that was started can be written to",
                    ));
                }
                let ran = match Program::start(order) {
                    Ok((program, _)) => program.finish().await,
                    Err(e) => Err(e),
                };
                match ran {
                    Ok(finished) => Ok((Value::Table(finished.to_lua(&lua)?), None)),
                    Err(e) => Ok((Value::Nil, Some(e.to_string()))),
                }
            },
        )?,
    )?;
    let programs = Rc::clone(programs);
    exec.set(
        "start",
        lua.create_function(move |lua, (argv, options): (Vec<String>, Option<Table>)| {
            let order = order(argv, options)?;
            let (program, controls) = match Program::start(order) {
                Ok(started) => started,
                Err(e) => return Ok((Value::Nil, Some(e.to_string()))),
            };
            let end = Rc::new(End::default());
            let handle = Handle {
                pid: program.group.leader,
                controls: RefCell::new(controls),
                end: Rc::clone(&end),
            };
            programs.add(async move {
                *end.result.borrow_mut() = Some(program.finish().await);
                end.came.notify_waiters();
            });
            Ok((Value::UserData(lua.create_userdata(handle)?), None))
        })?,
    )?;
    exec.set_metatable(Some(meta))?;
    Ok(exec)
}

fn order(argv: Vec<String>, options: Option<Table>) -> mlua::Result<Order> {
    if argv.is_empty() {
        return Err(mlua::Error::runtime("exec takes a program to run"));
    }
    let mut order = Order {
        argv,
        cwd: None,
        env: Vec::new(),
        clear_env: false,
        stdin: Input::Nothing,
        timeout: None,
        stdout: true,
        stderr: true,
        detach: false,
    };
    let Some(options) = options else {
        return Ok(order);
    };
    for name in options.pairs::<String, Value>() {
        let (name, value) = name?;
        let at = name.as_str();
        match at {
            "cwd" => order.cwd = options.get(at)?,
            "env" => {
                for pair in options.get::<Table>(at)?.pairs::<String, Value>() {
                    let (variable, value) = pair?;
                    let value = match value {
                        Value::Boolean(false) => None,
                        value => Some(value.to_string()?),
                    };
                    order.env.push((variable, value));
                }
            }
            "clear_env" => order.clear_env = options.get(at)?,
            "stdin" => {
                order.stdin = match value {
                    Value::Boolean(false) => Input::Nothing,
                    Value::Boolean(true) => Input::Open,
                    _ => Input::Text(options.get(at)?),
                }
            }
            "timeout" => order.timeout = Some(runtime::duration(options.get(at)?)?),
            "stdout" => order.stdout = options.get(at)?,
            "stderr" => order.stderr = options.get(at)?,
            "detach" => order.detach = options.get(at)?,
            _ => say("WARN", &format!("exec has no option {name}")),
        }
    }
    Ok(order)
}

impl Order {
    fn command(&self) -> std::io::Result<Command> {
        let (program, args) = self
            .argv
            .split_first()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        let kept = |keep: bool| if keep { Stdio::piped() } else { Stdio::null() };
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(kept(!matches!(self.stdin, Input::Nothing)))
            .stdout(kept(self.stdout))
            .stderr(kept(self.stderr))
            .kill_on_drop(!self.detach);
        if self.clear_env {
            command.env_clear();
        }
        for (name, value) in &self.env {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        // The right to resume this client is not a program's to have.
        command.env_remove("OSC7577_TOKEN");
        if let Some(cwd) = &self.cwd {
            command.current_dir(cwd);
        }
        #[cfg(unix)]
        command.process_group(0);
        Ok(command)
    }
}

/// A program and all it started, which end when this is dropped.
struct Group {
    child: Child,
    /// Its id until it was waited for: the system may use it again after.
    leader: Option<u32>,
    detached: bool,
}

impl Group {
    fn send(&mut self, signal: signals::ProcessSignal) {
        #[cfg(unix)]
        if let Some(leader) = self.leader {
            signals::send(leader, signal);
        }
        #[cfg(not(unix))]
        {
            let _ = signal;
            // It can have ended by itself, which is what was asked.
            let _ = self.child.start_kill();
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if !self.detached {
            self.send(signals::KILL);
        }
    }
}

/// A program that runs.
struct Program {
    group: Group,
    stdin: Option<tokio::process::ChildStdin>,
    stdout: Option<tokio::process::ChildStdout>,
    stderr: Option<tokio::process::ChildStderr>,
    /// What it reads, until the other end is dropped.
    input: mpsc::UnboundedReceiver<BString>,
    /// What it is sent.
    signals: mpsc::UnboundedReceiver<signals::ProcessSignal>,
    timeout: Option<Duration>,
}

/// The other ends, for the script.
struct Controls {
    input: Option<mpsc::UnboundedSender<BString>>,
    signals: mpsc::UnboundedSender<signals::ProcessSignal>,
}

impl Program {
    /// # Errors
    /// It did not start.
    fn start(order: Order) -> std::io::Result<(Self, Controls)> {
        let mut child = order.command()?.spawn()?;
        let (write, input) = mpsc::unbounded_channel();
        let (signal, signals) = mpsc::unbounded_channel();
        let write = match order.stdin {
            Input::Nothing => None,
            Input::Open => Some(write),
            Input::Text(text) => {
                // Its reader is right here, so it takes it.
                let _ = write.send(text);
                None
            }
        };
        let program = Self {
            stdin: child.stdin.take(),
            stdout: child.stdout.take(),
            stderr: child.stderr.take(),
            input,
            signals,
            timeout: order.timeout,
            group: Group {
                leader: child.id(),
                child,
                detached: order.detach,
            },
        };
        let controls = Controls {
            input: write,
            signals: signal,
        };
        Ok((program, controls))
    }

    /// Run it to its end, or to its timeout's.
    ///
    /// # Errors
    /// The system does not say how it ended.
    async fn finish(self) -> std::io::Result<Finished> {
        let Self {
            mut group,
            stdin,
            stdout: out,
            stderr: err,
            mut input,
            mut signals,
            timeout,
        } = self;
        let (mut stdout, mut stderr) = (Kept::default(), Kept::default());
        let mut timed_out = false;
        let status = {
            let streams = async {
                let feed = async move {
                    let Some(mut stdin) = stdin else { return };
                    while let Some(text) = input.recv().await {
                        // One that ends without reading it all is no failure.
                        if stdin.write_all(&text).await.is_err() {
                            return;
                        }
                    }
                };
                tokio::join!(feed, keep(out, &mut stdout), keep(err, &mut stderr));
            };
            tokio::pin!(streams);
            let mut read = false;
            let mut deadline = timeout.and_then(|by| Instant::now().checked_add(by));
            let status = loop {
                let ran_out = async {
                    match deadline {
                        Some(deadline) => tokio::time::sleep_until(deadline).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    status = group.child.wait() => break status?,
                    () = &mut streams, if !read => read = true,
                    Some(signal) = signals.recv() => group.send(signal),
                    () = ran_out => {
                        group.send(if timed_out { signals::KILL } else { signals::TERM });
                        deadline = if timed_out { None } else { Instant::now().checked_add(GRACE) };
                        timed_out = true;
                    }
                }
            };
            if timed_out {
                // What it started may have outlived the request to end.
                group.send(signals::KILL);
            }
            group.leader = None;
            if !read {
                let _ = tokio::time::timeout(TRAILING, &mut streams).await;
            }
            status
        };
        Ok(Finished {
            status,
            stdout,
            stderr,
            timed_out,
        })
    }
}

async fn keep(stream: Option<impl AsyncRead + Unpin>, kept: &mut Kept) {
    let Some(mut stream) = stream else {
        return;
    };
    let mut piece = vec![0; 16 * 1024];
    // A stream that fails has ended as far as the script can tell.
    while let Ok(read @ 1..) = stream.read(&mut piece).await {
        let room = KEPT - kept.bytes.len();
        kept.truncated |= read > room;
        kept.bytes.extend(piece.iter().take(read.min(room)));
    }
}

/// How a started program ended, once it did.
#[derive(Default)]
struct End {
    result: RefCell<Option<std::io::Result<Finished>>>,
    came: Notify,
}

impl End {
    async fn wait(&self) {
        loop {
            // Listening before looking, so that it cannot come in between.
            let came = self.came.notified();
            if self.result.borrow().is_some() {
                return;
            }
            came.await;
        }
    }

    fn to_lua(&self, lua: &Lua) -> mlua::Result<(Value, Option<String>)> {
        match &*self.result.borrow() {
            Some(Ok(finished)) => Ok((Value::Table(finished.to_lua(lua)?), None)),
            Some(Err(e)) => Ok((Value::Nil, Some(e.to_string()))),
            None => Ok((Value::Nil, Some("timeout".to_owned()))),
        }
    }
}

/// A started program as a script holds it.
struct Handle {
    pid: Option<u32>,
    controls: RefCell<Controls>,
    end: Rc<End>,
}

impl UserData for Handle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("pid", |_, this| Ok(this.pid));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_async_method("wait", |lua, this, seconds: Option<f64>| async move {
            match seconds.map(runtime::duration).transpose()? {
                // The result says whether it ended in time.
                Some(limit) => drop(tokio::time::timeout(limit, this.end.wait()).await),
                None => this.end.wait().await,
            }
            this.end.to_lua(&lua)
        });
        methods.add_method("write", |_, this, text: BString| {
            let controls = this.controls.borrow();
            let written = controls.input.as_ref().map(|input| input.send(text));
            Ok(match written {
                Some(Ok(())) => (Some(true), None),
                Some(Err(_)) | None => (None, Some("its input is closed")),
            })
        });
        methods.add_method("close_stdin", |_, this, ()| {
            this.controls.borrow_mut().input = None;
            Ok(())
        });
        methods.add_method("kill", |_, this, signal: Option<Value>| {
            let signal = match signal {
                None | Some(Value::Nil) => Some(signals::TERM),
                Some(signal) => signals::parse(&signal.to_string()?),
            };
            let signal =
                signal.ok_or_else(|| mlua::Error::runtime("there is no signal of that name"))?;
            // One that ended has nobody left to tell.
            Ok(this.controls.borrow().signals.send(signal).is_ok())
        });
        methods.add_method("running", |_, this, ()| {
            Ok(this.end.result.borrow().is_none())
        });
    }
}

impl Finished {
    fn to_lua(&self, lua: &Lua) -> mlua::Result<Table> {
        let result = lua.create_table()?;
        result.set("code", self.status.code().unwrap_or(-1))?;
        result.set("signal", signals::ended(self.status))?;
        result.set("stdout", lua.create_string(&self.stdout.bytes)?)?;
        result.set("stderr", lua.create_string(&self.stderr.bytes)?)?;
        result.set("timed_out", self.timed_out)?;
        result.set("truncated", self.stdout.truncated || self.stderr.truncated)?;
        result.set("ok", self.status.success() && !self.timed_out)?;
        Ok(result)
    }
}

#[cfg(all(test, unix))]
#[path = "exec_tests.rs"]
mod tests;
