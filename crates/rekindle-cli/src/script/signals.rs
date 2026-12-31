//! Signals by the names a script uses.

use std::process::ExitStatus;
use std::sync::{Arc, OnceLock};

use tokio::sync::Notify;

#[cfg(unix)]
use rustix::process::Signal;
#[cfg(unix)]
pub(super) use rustix::process::Signal as ProcessSignal;

#[cfg(unix)]
pub(super) const TERM: Signal = Signal::TERM;
#[cfg(unix)]
pub(super) const KILL: Signal = Signal::KILL;

/// Elsewhere a program can only be ended.
#[cfg(not(unix))]
#[derive(Clone, Copy)]
pub(super) struct ProcessSignal;

#[cfg(not(unix))]
pub(super) const TERM: ProcessSignal = ProcessSignal;
#[cfg(not(unix))]
pub(super) const KILL: ProcessSignal = ProcessSignal;

#[cfg(unix)]
const SIGNAL_NAMES: [(Signal, &str); 17] = [
    (Signal::HUP, "SIGHUP"),
    (Signal::INT, "SIGINT"),
    (Signal::QUIT, "SIGQUIT"),
    (Signal::ILL, "SIGILL"),
    (Signal::TRAP, "SIGTRAP"),
    (Signal::ABORT, "SIGABRT"),
    (Signal::BUS, "SIGBUS"),
    (Signal::FPE, "SIGFPE"),
    (Signal::KILL, "SIGKILL"),
    (Signal::USR1, "SIGUSR1"),
    (Signal::SEGV, "SIGSEGV"),
    (Signal::USR2, "SIGUSR2"),
    (Signal::PIPE, "SIGPIPE"),
    (Signal::ALARM, "SIGALRM"),
    (Signal::TERM, "SIGTERM"),
    (Signal::STOP, "SIGSTOP"),
    (Signal::CONT, "SIGCONT"),
];

/// The signal called `name`, or numbered so.
#[cfg(unix)]
pub(super) fn parse(name: &str) -> Option<Signal> {
    if let Ok(number) = name.parse() {
        return Signal::from_named_raw(number);
    }
    let named = SIGNAL_NAMES.iter().find(|(_, known)| *known == name);
    named.map(|(signal, _)| *signal)
}

#[cfg(not(unix))]
pub(super) fn parse(name: &str) -> Option<ProcessSignal> {
    matches!(name, "SIGTERM" | "SIGKILL").then_some(ProcessSignal)
}

/// Send `signal` to the program `leader`; one that ends programs, to all it
/// started too, when it leads them.
#[cfg(unix)]
pub(super) fn send(leader: u32, signal: Signal) {
    use rustix::process::{kill_process, kill_process_group, Pid};
    let Some(leader) = i32::try_from(leader).ok().and_then(Pid::from_raw) else {
        return;
    };
    let ends = [Signal::TERM, Signal::INT, Signal::QUIT, Signal::KILL].contains(&signal);
    // It can have ended by itself, and then there is nobody to tell.
    if !ends || kill_process_group(leader, signal).is_err() {
        let _ = kill_process(leader, signal);
    }
}

/// The name of the signal that ended a program.
#[cfg(unix)]
pub(super) fn ended(status: ExitStatus) -> Option<String> {
    use std::os::unix::process::ExitStatusExt as _;
    let number = status.signal()?;
    let named = SIGNAL_NAMES
        .iter()
        .find(|(known, _)| known.as_raw() == number);
    Some(named.map_or_else(|| format!("SIG{number}"), |(_, name)| (*name).to_owned()))
}

#[cfg(not(unix))]
pub(super) fn ended(_: ExitStatus) -> Option<String> {
    None
}

/// How this process was told to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Told {
    /// By the person.
    Interrupt,
    /// By the system.
    Terminate,
    /// Its terminal is gone.
    Hangup,
}

impl Told {
    /// The code a shell gives such an end.
    pub(super) const fn code(self) -> u8 {
        match self {
            Self::Interrupt => 130,
            Self::Terminate => 143,
            Self::Hangup => 129,
        }
    }

    #[cfg(unix)]
    pub(super) const fn signal(self) -> Signal {
        match self {
            Self::Interrupt => Signal::INT,
            Self::Terminate => Signal::TERM,
            Self::Hangup => Signal::HUP,
        }
    }
}

/// Wait until this process is told to end.
///
/// # Errors
/// The system does not let it be told.
#[cfg(unix)]
pub(super) async fn told_to_end() -> std::io::Result<Told> {
    use tokio::signal::unix::{signal, SignalKind};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut end = signal(SignalKind::terminate())?;
    let mut gone = signal(SignalKind::hangup())?;
    Ok(tokio::select! {
        _ = interrupt.recv() => Told::Interrupt,
        _ = end.recv() => Told::Terminate,
        _ = gone.recv() => Told::Hangup,
    })
}

#[cfg(not(unix))]
pub(super) async fn told_to_end() -> std::io::Result<Told> {
    tokio::signal::ctrl_c().await?;
    Ok(Told::Interrupt)
}

/// Whether a script was told to end, for its own thread to see.
#[derive(Default)]
pub(super) struct Ending {
    told: OnceLock<Told>,
    came: Notify,
}

impl Ending {
    pub(super) fn told(&self) -> Option<Told> {
        self.told.get().copied()
    }

    pub(super) async fn wait(&self) -> Told {
        loop {
            if let Some(told) = self.told() {
                return told;
            }
            self.came.notified().await;
        }
    }
}

/// Listen for the end on a thread of its own, since a script that never waits
/// leaves its thread no time to.
///
/// # Errors
/// The system has no thread for it.
pub(super) fn listen(ending: Arc<Ending>) -> std::io::Result<()> {
    let listener = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    std::thread::Builder::new()
        .name("script-ending".to_owned())
        .spawn(move || match listener.block_on(told_to_end()) {
            Ok(told) => {
                // It is told once: this is the only thread that tells it.
                let _ = ending.told.set(told);
                ending.came.notify_one();
            }
            Err(error) => tracing::warn!(%error, "a script cannot be told to end"),
        })?;
    Ok(())
}
