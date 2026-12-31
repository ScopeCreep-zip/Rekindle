//! A frontend attached to one of the user's sessions: the connection machine.
//!
//! The Host holds the session and gives it a revision with each change. A
//! client shows the newest copy it has, and reads the session again when an
//! event names a newer one. It loses its place in two ways:
//!
//! - **the link is lost**: what it shows stays, marked as not current, while
//!   it connects again;
//! - **the Host resets the stream**: the identity was locked or changed, or
//!   the client fell behind. The frame does not say which, so nothing is shown
//!   until the Host has answered that the identity is unlocked.
//!
//! The machine is pure. The caller performs each [`Effect`] and reports back,
//! naming the [`Attempt`] it belongs to, so that an answer from an earlier
//! connection changes nothing. [`Attached`] is that caller, for every frontend.

mod driver;

pub use driver::{Attached, Connector, Update};

use std::time::Duration;

use rekindle_types::subscription_events::StopReason;
use rekindle_workspace::session::{Revision, SessionId};
use rekindle_workspace::step::Step;
use rekindle_workspace::workspace::Workspace;

/// How often opening is tried before the user is asked: two minutes, by
/// [`delay`].
const MAX_TRIES: u32 = 18;

/// How long to wait before a try, counted from 0.
const fn delay(tries: u32) -> Duration {
    Duration::from_secs(match tries {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 4,
        _ => 8,
    })
}

/// One opening of the session. Every answer names the one it was asked in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Attempt(u64);

/// How far opening got. This is shown and logged in place of the error, which
/// may name a path or a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Connecting,
    Subscribing,
    ReadingSession,
}

impl Stage {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Connecting => "connecting to Rekindle",
            Self::Subscribing => "asking for events",
            Self::ReadingSession => "reading the session",
        }
    }
}

/// Why the Host did not open the session. Trying again would not help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// No identity is unlocked, or not for this client.
    Locked,
    /// The session was deleted.
    NoSession,
    /// This client and the Host are different builds.
    OtherBuild,
    /// The Host this client starts is of another build. None is running.
    StaleDaemon,
}

/// Why an attachment is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Ended {
    #[error("this session was deleted")]
    Deleted,
    #[error("Another version of Rekindle is open. Quit it, or update both to the same version.")]
    OtherBuild,
    #[error(
        "The rekindled beside this client is another build. Build or install the two together."
    )]
    StaleDaemon,
    /// Nothing is left to show, and the client quits.
    #[error("everything on this device was deleted")]
    Wiped,
}

/// Why a change cannot be asked for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Blocked {
    #[error("the session is still opening")]
    Opening,
    #[error("Rekindle does not answer; this is what was shown last")]
    NotCurrent,
    #[error("Rekindle is locked")]
    Locked,
    #[error("no session is open")]
    NoSession,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Detached,
    /// `shown` is what was last current, when only the link was lost.
    Opening {
        tries: u32,
        /// How far the last try got, once one failed.
        failed: Option<Stage>,
        /// The newest revision an event named while opening.
        newest: Revision,
        shown: Option<Workspace>,
    },
    /// Every try failed. The user may ask for more ([`Event::Retry`]).
    GaveUp {
        stage: Stage,
        shown: Option<Workspace>,
    },
    Live {
        workspace: Workspace,
        /// The newest revision an event named.
        newest: Revision,
        /// The session was asked for and has not come yet.
        reading: bool,
    },
    Locked,
    Ended(Ended),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The user picked a session.
    Show(SessionId),
    /// The session as the Host has it: opened, read again, or the answer to a
    /// change this client asked for.
    Current(Attempt, Workspace),
    /// A step of opening failed on the way.
    Failed(Attempt, Stage),
    /// The Host answered that it does not open the session.
    Refused(Attempt, Refused),
    /// The link of this attempt closed.
    Lost(Attempt),
    /// `StreamFrame::InvalidSession`.
    Reset(Attempt),
    /// `WorkspaceEvent::SessionChanged`.
    Changed(SessionId, Revision),
    /// `WorkspaceEvent::SessionListStale`: ours may be the one deleted.
    ListChanged,
    /// `StreamFrame::HostStopping`.
    Stopping(StopReason),
    /// The Host answers this client again.
    Unlocked(Attempt),
    /// The user asked to try again.
    Retry,
    Detach,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// After `after`: connect unless a link is up, subscribe unless events
    /// come already, then read `session`, or the first one there is.
    Open {
        attempt: Attempt,
        session: Option<SessionId>,
        after: Duration,
    },
    /// Read `session` again over the link that is up.
    Read {
        attempt: Attempt,
        session: SessionId,
    },
    /// Ask until the Host answers this client again.
    AwaitUnlock(Attempt),
    /// Drop every name, message and draft from the screen and from memory.
    Clear,
    /// Close the link.
    Close,
}

/// An attachment: which session, and how it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    attempt: Attempt,
    /// The session to open; the first one there is until one was opened.
    session: Option<SessionId>,
    state: State,
}

type Next = Step<Attachment, Effect>;

impl Attachment {
    /// Attach to `session`, or to the first one there is.
    pub fn new(session: Option<SessionId>) -> Next {
        Self {
            attempt: Attempt::default(),
            session,
            state: State::Detached,
        }
        .open(None)
    }

    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// The attempt every request made now belongs to.
    #[must_use]
    pub const fn attempt(&self) -> Attempt {
        self.attempt
    }

    /// What to draw, and whether it is current.
    #[must_use]
    pub const fn shown(&self) -> Option<(&Workspace, bool)> {
        match &self.state {
            State::Live { workspace, .. } => Some((workspace, true)),
            State::Opening {
                shown: Some(workspace),
                ..
            }
            | State::GaveUp {
                shown: Some(workspace),
                ..
            } => Some((workspace, false)),
            State::Opening { shown: None, .. }
            | State::GaveUp { shown: None, .. }
            | State::Detached
            | State::Locked
            | State::Ended(_) => None,
        }
    }

    /// The session, when a change to it can be asked for now.
    ///
    /// # Errors
    /// It cannot, and why.
    pub const fn changeable(&self) -> Result<&SessionId, Blocked> {
        match &self.state {
            State::Live { workspace, .. } => Ok(workspace.session().id()),
            State::Opening { shown: None, .. } => Err(Blocked::Opening),
            State::Opening { shown: Some(_), .. } | State::GaveUp { .. } => {
                Err(Blocked::NotCurrent)
            }
            State::Locked => Err(Blocked::Locked),
            State::Detached | State::Ended(_) => Err(Blocked::NoSession),
        }
    }

    pub fn step(self, event: Event) -> Next {
        match event {
            Event::Show(session) => Self {
                session: Some(session),
                ..self
            }
            .open(None),
            Event::Detach => self.over(State::Detached),
            Event::Stopping(StopReason::DataWiped) => self.over(State::Ended(Ended::Wiped)),
            // The link closes next, and that is what counts.
            Event::Stopping(StopReason::Requested | StopReason::Fault) => Step::to(self),
            Event::Retry => match self.state {
                State::GaveUp { shown, .. } => Self {
                    state: State::Detached,
                    ..self
                }
                .open(shown),
                // A mismatch is put right outside this client, and then it
                // goes on where it is.
                State::Locked | State::Ended(Ended::OtherBuild | Ended::StaleDaemon) => {
                    self.open(None)
                }
                State::Detached
                | State::Opening { .. }
                | State::Live { .. }
                | State::Ended(Ended::Deleted | Ended::Wiped) => Step::to(self),
            },
            Event::Unlocked(attempt) => {
                if attempt == self.attempt && self.state == State::Locked {
                    self.open(None)
                } else {
                    Step::to(self)
                }
            }
            Event::Changed(session, revision) => {
                if self.session.as_ref() == Some(&session) {
                    self.named(revision)
                } else {
                    Step::to(self)
                }
            }
            Event::ListChanged => self.read_again(),
            Event::Current(attempt, _)
            | Event::Failed(attempt, _)
            | Event::Refused(attempt, _)
            | Event::Lost(attempt)
            | Event::Reset(attempt)
                if attempt != self.attempt =>
            {
                Step::to(self)
            }
            Event::Current(_, workspace) => self.current(workspace),
            Event::Failed(_, stage) => self.failed(stage),
            Event::Refused(_, refused) => self.refused(refused),
            Event::Lost(_) => self.lost(),
            Event::Reset(_) => self.reset(),
        }
    }

    /// Open the session in a new attempt, keeping `shown` on screen.
    fn open(self, shown: Option<Workspace>) -> Next {
        let attempt = Attempt(self.attempt.0 + 1);
        let clear = shown.is_none();
        let next = Step::to(Self {
            attempt,
            session: self.session.clone(),
            state: State::Opening {
                tries: 0,
                failed: None,
                newest: Revision::default(),
                shown,
            },
        });
        let next = if clear {
            next.with(Effect::Clear)
        } else {
            next
        };
        next.with(Effect::Open {
            attempt,
            session: self.session,
            after: delay(0),
        })
    }

    /// End in `state`, with nothing left on screen or connected.
    fn over(self, state: State) -> Next {
        Step::to(Self {
            attempt: Attempt(self.attempt.0 + 1),
            session: self.session,
            state,
        })
        .with(Effect::Clear)
        .with(Effect::Close)
    }

    fn current(self, workspace: Workspace) -> Next {
        let (held, newest) = match self.state {
            // Whatever was shown is replaced, also by a lower revision: a Host
            // that crashed goes on from the last copy it saved.
            State::Opening { newest, .. } => (None, newest),
            State::Live {
                workspace, newest, ..
            } => (Some(workspace), newest),
            State::Detached | State::GaveUp { .. } | State::Locked | State::Ended(_) => {
                return Step::to(self);
            }
        };
        // Two answers can cross: the older one changes nothing.
        let workspace = match held {
            Some(held) if held.session().revision() > workspace.session().revision() => held,
            _ => workspace,
        };
        let session = workspace.session().id().clone();
        let behind = workspace.session().revision() < newest;
        let next = Step::to(Self {
            attempt: self.attempt,
            session: Some(session.clone()),
            state: State::Live {
                workspace,
                newest,
                reading: behind,
            },
        });
        if behind {
            return next.with(Effect::Read {
                attempt: self.attempt,
                session,
            });
        }
        next
    }

    /// An event named `revision`.
    fn named(mut self, revision: Revision) -> Next {
        let behind = match &mut self.state {
            State::Opening { newest, .. } => {
                *newest = revision.max(*newest);
                false
            }
            State::Live {
                workspace, newest, ..
            } => {
                *newest = revision.max(*newest);
                workspace.session().revision() < *newest
            }
            State::Detached | State::GaveUp { .. } | State::Locked | State::Ended(_) => false,
        };
        if behind {
            self.read_again()
        } else {
            Step::to(self)
        }
    }

    /// Ask for the session, unless an answer is already on its way: that one
    /// is compared with the newest revision when it comes.
    fn read_again(mut self) -> Next {
        let State::Live {
            workspace, reading, ..
        } = &mut self.state
        else {
            return Step::to(self);
        };
        if *reading {
            return Step::to(self);
        }
        *reading = true;
        let effect = Effect::Read {
            attempt: self.attempt,
            session: workspace.session().id().clone(),
        };
        Step::to(self).with(effect)
    }

    fn failed(self, stage: Stage) -> Next {
        match self.state {
            State::Opening {
                tries,
                failed: _,
                newest,
                shown,
            } => {
                let tries = tries + 1;
                if tries >= MAX_TRIES {
                    return Step::to(Self {
                        state: State::GaveUp { stage, shown },
                        ..self
                    });
                }
                let effect = Effect::Open {
                    attempt: self.attempt,
                    session: self.session.clone(),
                    after: delay(tries),
                };
                Step::to(Self {
                    state: State::Opening {
                        tries,
                        failed: Some(stage),
                        newest,
                        shown,
                    },
                    ..self
                })
                .with(effect)
            }
            // The session could not be read again: the link is no good.
            State::Live { .. } => self.lost(),
            State::Detached | State::GaveUp { .. } | State::Locked | State::Ended(_) => {
                Step::to(self)
            }
        }
    }

    fn refused(self, refused: Refused) -> Next {
        match self.state {
            State::Opening { .. } | State::Live { .. } => match refused {
                // The link stays: this client may unlock over it.
                Refused::Locked => {
                    let attempt = self.attempt;
                    Step::to(Self {
                        state: State::Locked,
                        ..self
                    })
                    .with(Effect::Clear)
                    .with(Effect::AwaitUnlock(attempt))
                }
                Refused::NoSession => self.over(State::Ended(Ended::Deleted)),
                Refused::OtherBuild => self.over(State::Ended(Ended::OtherBuild)),
                Refused::StaleDaemon => self.over(State::Ended(Ended::StaleDaemon)),
            },
            State::Detached | State::GaveUp { .. } | State::Locked | State::Ended(_) => {
                Step::to(self)
            }
        }
    }

    fn lost(self) -> Next {
        match self.state {
            State::Live { workspace, .. } => Self {
                state: State::Detached,
                ..self
            }
            .open(Some(workspace)),
            State::Opening { .. } => self.failed(Stage::Connecting),
            State::Locked => self.open(None),
            State::Detached | State::GaveUp { .. } | State::Ended(_) => Step::to(self),
        }
    }

    fn reset(self) -> Next {
        match self.state {
            State::Live { .. } | State::Opening { .. } | State::Locked => self.open(None),
            State::Detached | State::GaveUp { .. } | State::Ended(_) => Step::to(self),
        }
    }
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod tests;
