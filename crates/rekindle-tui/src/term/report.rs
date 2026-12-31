//! What this client tells the terminal of itself: what it is doing (OSC
//! 7501) and how it is started again (OSC 7577). A terminal that knows
//! neither ignores both. Nothing of the person's is in either: a status is
//! one of our own sentences, and a session goes by its random id.

use std::ffi::OsStr;
use std::path::Path;

use base64::prelude::{Engine as _, BASE64_STANDARD as STANDARD};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

/// Where the terminal gives the token that a resume report is proved with.
pub(super) const RESUME_TOKEN: &str = "OSC7577_TOKEN";

/// The longest resume report every terminal takes, its ends included.
const RESUME_BYTES: usize = 2048;

/// What the client is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    /// At rest until the person does something.
    Idle,
    Working,
    /// It cannot go on without the person.
    Blocked(Wants),
    /// It stopped and does not go on by itself.
    Failed,
}

/// What it cannot go on without.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wants {
    Permission,
    Auth,
}

/// What it is doing, and one sentence of ours about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalStatus {
    pub doing: Doing,
    pub says: Option<&'static str>,
}

impl TerminalStatus {
    fn sequence(self) -> String {
        let doing = match self.doing {
            Doing::Idle => "idle",
            Doing::Working => "working",
            Doing::Blocked(Wants::Permission) => "blocked:kind=permission",
            Doing::Blocked(Wants::Auth) => "blocked:kind=auth",
            Doing::Failed => "error",
        };
        let says = self
            .says
            .map_or_default(|says| format!(":msg={}", STANDARD.encode(says)));
        format!("\x1b]7501;state={doing}:app=rekindle{says}\x1b\\")
    }
}

/// The command that starts this client again, without its session, or `None`
/// when it has none that can be told: an argument that is not text, or
/// holds a control character.
///
/// A program started by its bare name is found by that name again, wherever
/// an update put it. One started by a path is only sure to be at that path.
#[must_use]
pub fn command(started_as: &OsStr, config: Option<&Path>) -> Option<Vec<String>> {
    let absolute = |path: &Path| std::path::absolute(path).ok()?.to_str().map(str::to_owned);
    let as_path = Path::new(started_as);
    let program = if as_path.components().count() > 1 {
        absolute(as_path)?
    } else {
        started_as.to_str()?.to_owned()
    };
    let mut command = vec![program];
    if let Some(config) = config {
        command.extend(["--config".to_owned(), absolute(config)?]);
    }
    let tellable = !command[0].is_empty()
        && !command[0].starts_with('-')
        && !command.iter().any(|word| word.contains(char::is_control));
    tellable.then_some(command)
}

/// The proof a terminal asks for, and what to tell it.
struct Resume {
    token: Zeroizing<String>,
    command: Vec<String>,
}

impl Resume {
    /// The report `pairs`, proved with the token.
    fn proved(&self, pid: u32, at: u64, pairs: &str) -> String {
        let body = format!("pid={pid}:time={at}:{pairs}");
        let mut hash = Sha256::new();
        hash.update(body.as_bytes());
        hash.update(b":");
        hash.update(self.token.as_bytes());
        let mac = hex::encode(hash.finalize());
        format!("\x1b]7577;{body}:mac={mac}\x1b\\")
    }

    fn cleared(&self, pid: u32, at: u64) -> String {
        self.proved(pid, at, "clear=1")
    }

    /// How to attach to `session` again. One too long for every terminal to
    /// take clears what an earlier report said, which is no longer so.
    fn attaching(&self, pid: u32, at: u64, session: &str) -> String {
        let words = self.command.iter().map(String::as_str);
        let argv: Vec<String> = words
            .chain(["--session", session])
            .map(|word| STANDARD.encode(word))
            .collect();
        let report = self.proved(pid, at, &format!("argv={}", argv.join(",")));
        if report.len() > RESUME_BYTES {
            return self.cleared(pid, at);
        }
        report
    }
}

/// Whether `token` is one a terminal gives.
fn is_token(token: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    (22..=64).contains(&token.len()) && token.bytes().all(allowed)
}

/// What the terminal was told last, so that it is told only what changed.
#[derive(Default)]
pub(super) struct Reporter {
    resume: Option<Resume>,
    status: Option<TerminalStatus>,
    session: Option<String>,
    resend: bool,
}

impl Reporter {
    /// Terminal ownership was regained; repeat reports without losing a locked session.
    pub(super) fn regained(&mut self) {
        self.status = None;
        self.resend = true;
    }

    /// `token` is what the terminal gave, if it did.
    pub(super) fn new(token: Option<String>, command: Option<Vec<String>>) -> Self {
        let resume = token
            .map(Zeroizing::new)
            .filter(|token| is_token(token))
            .zip(command)
            .map(|(token, command)| Resume { token, command });
        Self {
            resume,
            ..Self::default()
        }
    }

    /// What to write now that the client is doing `status` and shows
    /// `session`. While it shows none, as before an unlock, the last one is
    /// still what to come back to. Without the time `at` nothing can be
    /// proved, so the session is told once there is one.
    pub(super) fn tell(
        &mut self,
        status: TerminalStatus,
        session: Option<&str>,
        pid: u32,
        at: Option<u64>,
    ) -> String {
        let mut said = String::new();
        if self.status != Some(status) {
            self.status = Some(status);
            said.push_str(&status.sequence());
        }
        let target = session.or_else(|| self.resend.then_some(self.session.as_deref()).flatten());
        if let (Some(resume), Some(session), Some(at)) = (&self.resume, target, at) {
            if self.resend || self.session.as_deref() != Some(session) {
                said.push_str(&resume.attaching(pid, at, session));
                self.session = Some(session.to_owned());
                self.resend = false;
            }
        }
        said
    }

    /// What to write when the person leaves: there is nothing to come back
    /// to. Not for a terminal that ends under the client, which is what the
    /// report is for.
    pub(super) fn leave(&mut self, pid: u32, at: Option<u64>) -> String {
        self.resend = false;
        let mut said = String::new();
        if self.status.take().is_some() {
            said.push_str("\x1b]7501;state=clear\x1b\\");
        }
        if let (Some(resume), Some(_), Some(at)) = (&self.resume, self.session.take(), at) {
            said.push_str(&resume.cleared(pid, at));
        }
        said
    }
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
