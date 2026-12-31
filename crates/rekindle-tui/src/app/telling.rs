//! What the client is doing, for the terminal around it to show while the
//! person looks elsewhere. It says what is wanted of them and never what is
//! in a review, a message or a name.

use rekindle_client::attach::{Ended, State};

use super::App;
use crate::overlay::prompt::Asking;
use crate::overlay::Over;
use crate::term::{Doing, TerminalStatus, Wants};
use crate::words::outside as words;

impl App {
    pub(super) fn status(&self) -> TerminalStatus {
        let status = |doing, says| TerminalStatus {
            doing,
            says: Some(says),
        };
        for over in self.focus.overlays() {
            match over {
                Over::Review(_) => {
                    return status(Doing::Blocked(Wants::Permission), words::TELLS_REVIEW);
                }
                Over::Prompt(prompt) if matches!(prompt.asking, Asking::RestartDaemon) => {
                    return if prompt.pending {
                        status(Doing::Working, words::TELLS_RESTARTING)
                    } else {
                        status(Doing::Blocked(Wants::Permission), words::TELLS_RESTART)
                    };
                }
                Over::Prompt(_) | Over::Picker(_) | Over::Labels(_) => {}
            }
        }
        match self.attached.attachment().state() {
            State::Live { .. } => TerminalStatus {
                doing: if self.jobs.is_working() {
                    Doing::Working
                } else {
                    Doing::Idle
                },
                says: None,
            },
            State::Locked => status(Doing::Blocked(Wants::Auth), words::TELLS_LOCKED),
            State::Detached | State::Opening { .. } => {
                status(Doing::Working, words::TELLS_CONNECTING)
            }
            State::GaveUp { .. }
            | State::Ended(
                Ended::OtherBuild | Ended::StaleDaemon | Ended::Deleted | Ended::Wiped,
            ) => status(Doing::Failed, words::TELLS_STOPPED),
        }
    }

    /// The node's time, in the seconds a report is dated with.
    pub(super) fn told_at(&self) -> Option<u64> {
        self.attached.now_ms().map(|now| now / 1000)
    }

    /// The session shown, by the id it can be attached to again.
    pub(super) fn session_shown(&self) -> Option<&str> {
        Some(self.workspace()?.session().id().as_str())
    }
}
