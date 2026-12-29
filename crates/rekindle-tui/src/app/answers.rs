//! What comes back: the attachment's news, and the answers to what was
//! asked.

use std::sync::Arc;

use rekindle_client::attach::{self, Ended, State, Update};
use rekindle_client::ClientError;

use super::App;
use crate::input::mode::{Focus, Mode};
use crate::jobs::Done;
use crate::login::Login;
use crate::overlay::toast::Level;
use crate::store::fetch::{Arrived, Need};
use crate::store::Store;

impl App {
    pub(super) fn update(&mut self, update: Update) {
        self.frames.soon();
        match update {
            Update::Attachment => self.attachment_changed(),
            Update::Clear => self.clear(),
            Update::Event(event) => self.news(&event),
            Update::Opened(panes) => self.opened(&panes),
            Update::NotChanged(why) => self.say(Level::Warning, &why),
        }
    }

    fn attachment_changed(&mut self) {
        match self.attached.attachment().state() {
            State::Ended(Ended::Wiped) => {
                self.quit = true;
                return;
            }
            State::Ended(Ended::Deleted) => {
                let gone = self.others.first().cloned();
                if let Some(next) = gone {
                    self.others.remove(0);
                    self.say(Level::Warning, "That session was deleted");
                    self.attached.step(attach::Event::Show(next));
                }
                return;
            }
            State::Locked => {
                if let Some(client) = self.attached.link() {
                    self.jobs.identities(client);
                }
                return;
            }
            State::Detached
            | State::Opening { .. }
            | State::GaveUp { .. }
            | State::Live { .. }
            | State::Ended(Ended::OtherBuild) => {}
        }
        if let Some((workspace, view)) = self.here() {
            view.settle(workspace);
        }
        // The first live copy since the link came up: what is held may have
        // missed something.
        if self.attached.host().is_ok() && self.store.me.is_none() {
            self.ask_agent = false;
            self.reload();
        }
        let state = self.snapshot();
        if !state.writable {
            self.focus.moved(&state);
        }
    }

    fn reload(&mut self) {
        let needs = self.store.opened();
        self.need(needs);
        let wanted = self.composers.attached();
        self.want(wanted);
        if let Ok(client) = self.attached.host() {
            let client = Arc::clone(client);
            self.jobs.held(&client);
            self.jobs.skin(&client);
        }
    }

    /// Drop every name, message and draft.
    fn clear(&mut self) {
        let shown = self
            .workspace()
            .map(|workspace| workspace.session().id().clone());
        self.others = self
            .live_sessions()
            .map(|session| session.id.clone())
            .filter(|session| Some(session) != shown.as_ref())
            .collect();
        self.jobs.clear();
        self.store = Store::default();
        self.composers.clear();
        self.login = Login::default();
        self.toasts.clear();
        self.last_picker = None;
        self.focus = Focus::new(Mode::from(self.keymap.start));
        self.read.clear();
        self.reported.clear();
        (self.read_due, self.typing, self.leaving) = (None, None, None);
        self.empty_clipboard();
    }

    pub(super) fn done(&mut self, done: Done) {
        self.frames.soon();
        match done {
            Done::Fetched(need, Ok(arrived)) => {
                let communities = matches!(arrived, Arrived::Communities(_));
                if let Arrived::Status(status) = &arrived {
                    tracing::info!(state = %status.state, "attached");
                }
                let needs = self.store.arrived(arrived);
                self.need(needs);
                if communities && need == Need::Communities {
                    self.open_default();
                }
            }
            Done::Fetched(need @ Need::Page(..), Err(error)) => {
                self.store.failed(&need, &reason(&error));
            }
            // Something is missing from the screen, so it is said, unless the
            // link is down: then the status says so, and all is asked again.
            Done::Fetched(_, Err(error)) => {
                if self.attached.host().is_ok() {
                    self.say(Level::Warning, &format!("Not loaded: {}", reason(&error)));
                }
            }
            Done::Answered {
                after,
                result,
                review,
            } => self.answered(after, result, review),
            Done::Page(page, contents) => self.fill_page(&page, contents),
            Done::Held(reviews) => self.held(reviews),
            Done::Skin(skin) => {
                if let Err(error) = self.theme.apply_skin(&skin) {
                    self.say(
                        Level::Warning,
                        &format!("The skin was not applied: {error}"),
                    );
                }
            }
            Done::Identities(identities) => {
                // Only on the way in: asked again after a lock, it would undo
                // what the user just did.
                if std::mem::take(&mut self.ask_agent) {
                    if let Some(client) = self.attached.link() {
                        self.jobs.agent(client, &identities);
                    }
                }
                self.login.identities(identities);
            }
            Done::NoAgent(why) => {
                if let Some(why) = why {
                    self.login.refused(why.to_string());
                }
            }
        }
    }

    /// The community to begin in, opened once.
    fn open_default(&mut self) {
        let Some(wanted) = self.config.default_community.take() else {
            return;
        };
        let found = self
            .store
            .communities
            .iter()
            .flatten()
            .find(|community| community.view.id == wanted || community.view.name == wanted);
        match found.map(|community| community.view.id.clone()) {
            Some(id) => self.open_community(&id),
            None => self.say(
                Level::Warning,
                "tui.default_community names no community of yours",
            ),
        }
    }
}

/// What the user reads of an error: the Host's words when it gave some.
pub(super) fn reason(error: &ClientError) -> String {
    match error {
        ClientError::Daemon {
            message,
            remediation: Some(what_to_do),
            ..
        } => format!("{message}. {what_to_do}"),
        ClientError::Daemon { message, .. } => message.clone(),
        error => error.to_string(),
    }
}
