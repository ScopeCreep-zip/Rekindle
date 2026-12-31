//! What comes back: the attachment's news, and the answers to what was
//! asked.

use std::sync::Arc;

use rekindle_client::attach::{self, Ended, State, Update};
use rekindle_client::ClientError;

use super::App;
use crate::input::mode::{Focus, Mode};
use crate::jobs::{After, Done, Lost};
use crate::login::Login;
use crate::overlay::toast::Level;
use crate::store::fetch::{Arrived, Need};
use crate::store::Store;
use crate::words::{fault, Act, Moment};

impl App {
    pub(super) fn update(&mut self, update: Update) {
        self.frames.soon();
        match update {
            Update::Attachment => self.attachment_changed(),
            Update::Clear => self.clear(),
            Update::Event(event) => self.news(&event),
            Update::Opened(panes) => self.opened(&panes),
            Update::NotChanged(error) => {
                self.keeping = None;
                self.say(Level::Warning, &reason(&error));
            }
        }
    }

    fn attachment_changed(&mut self) {
        self.refresh_pages(|_| true);
        match self.attached.attachment().state() {
            State::Ended(Ended::Wiped) => {
                self.quit = true;
                return;
            }
            State::Ended(Ended::Deleted) => {
                let gone = self.others.first().cloned();
                if let Some(next) = gone {
                    self.others.remove(0);
                    self.say(Level::Warning, fault::SESSION_DELETED);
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
            State::Ended(Ended::OtherBuild | Ended::StaleDaemon) => {
                self.show(crate::overlay::page::Page::Connection);
                if !self.restart_offered && !self.jobs.is_restarting() {
                    self.restart_offered = true;
                    let evidence = self
                        .attached
                        .failure()
                        .unwrap_or(crate::words::service::BUILDS_UNKNOWN)
                        .to_owned();
                    self.ask_again(crate::overlay::prompt::Asking::RestartDaemon, "", &evidence);
                }
                return;
            }
            State::Live { .. } => {
                self.restart_offered = false;
            }
            State::Detached | State::Opening { .. } | State::GaveUp { .. } => {}
        }
        let is_another = self.here().is_some_and(|(workspace, view)| {
            view.settle(workspace);
            let drawn = view.followed.map(|(pane, ..)| pane);
            drawn.is_some() && drawn != view.focused(workspace).map(|pane| pane.id)
        });
        if self.attached.host().is_err() {
            self.keeping = None;
        }
        // The first live copy since the link came up: what is held may have
        // missed something.
        if self.attached.host().is_ok() && self.store.me.is_none() {
            self.ask_factors = false;
            self.reload();
        }
        // The pane that had the keys is gone, or takes no text any more. Any
        // other change leaves the keys and an open menu alone.
        let state = self.snapshot();
        if is_another || (self.focus.mode() == Mode::Insert && !state.writable) {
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
        self.visits.clear();
        self.login = Login::default();
        self.toasts.clear();
        self.last_picker = None;
        self.gathered.clear();
        self.completing = super::completing::Completing::default();
        self.seeking = None;
        self.focus = Focus::new(Mode::from(self.keymap.start));
        self.tabs = super::tabs::Tabs::default();
        self.read.clear();
        self.reported.clear();
        (self.read_due, self.typing, self.leaving) = (None, None, None);
        self.empty_clipboard();
    }

    pub(super) fn done(&mut self, done: Done) {
        self.frames.soon();
        match done {
            Done::Restarted(result) => {
                let succeeded = result.is_ok();
                self.jobs.restart_report = Some(match result {
                    Ok(_) => crate::words::service::RESTARTED.to_owned(),
                    Err(
                        error @ (ClientError::StaleDaemon { .. }
                        | ClientError::BuildMismatch { .. }),
                    ) => {
                        let build = crate::overlay::page::connection::BUILD;
                        crate::words::service::other_build(error, build)
                    }
                    Err(error) => crate::words::service::restart_failed(&reason(&error)),
                });
                self.show(crate::overlay::page::Page::Connection);
                self.refresh_pages(|page| *page == crate::overlay::page::Page::Connection);
                self.focus.close_where(|over| matches!(over,
                    crate::overlay::Over::Prompt(prompt)
                        if matches!(prompt.asking, crate::overlay::prompt::Asking::RestartDaemon)
                ));
                if succeeded {
                    self.attached.step(attach::Event::Retry);
                } else if let Some(report) = self.jobs.restart_report.clone() {
                    self.prompt(crate::overlay::prompt::Asking::ServiceError(report), "");
                }
            }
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
            // The network's strength is the status row's to say. Not knowing
            // it is what that row shows already, and is no news.
            Done::Fetched(Need::Bars, Err(_)) => {}
            // Something is missing from the screen, so it is said, unless the
            // link is down: then the status says so, and all is asked again.
            Done::Fetched(_, Err(error)) => {
                if self.attached.host().is_ok() {
                    let said = format!("{}: {}", fault::DID_NOT_LOAD, reason(&error));
                    self.say(Level::Warning, &said);
                }
            }
            Done::Answered {
                after,
                result,
                review,
            } => self.answered(after, result, review),
            Done::Page(page, contents) => self.fill_page(&page, contents),
            Done::Held(reviews) => self.held(reviews),
            Done::Skin(skin) => self.apply_skin(&skin),
            Done::Identities(identities) => {
                // Only on the way in: asked again after a lock, it would undo
                // what the user just did.
                if std::mem::take(&mut self.ask_factors) {
                    if let Some(client) = self.attached.link() {
                        self.jobs.unlock(client, &identities);
                    }
                }
                self.login.identities(identities);
            }
            Done::NoFactor(why) => {
                if let Some(why) = why {
                    self.login.refused(why.to_string());
                }
            }
            Done::Broke(lost) => self.broke(lost),
            Done::Picture {
                attachment,
                picture,
            } => {
                let picture = picture.map(|picture| *picture);
                self.store.pictures.arrived(&attachment, picture);
            }
            Done::Opened { taken: true, .. } => {
                self.say(Level::Done, Act::OpenLink.at(Moment::Worked));
            }
            // No browser can be reached from here (over SSH, on a console):
            // the address is given to the clipboard, which says what became
            // of it.
            Done::Opened {
                address,
                taken: false,
            } => {
                self.say(Level::Info, Act::OpenLink.at(Moment::BrokeOff));
                self.copy(&address);
            }
        }
    }

    /// A request broke off with no answer. What waited on it stops waiting,
    /// and what was asked to be done is said to be unknown, never done or
    /// refused.
    fn broke(&mut self, lost: Lost) {
        match lost {
            Lost::Fetch(need @ Need::Page(..)) => self.store.failed(&need, fault::BROKE),
            Lost::Fetch(_) => {
                let said = format!("{}: {}", fault::DID_NOT_LOAD, fault::BROKE);
                self.say(Level::Warning, &said);
            }
            Lost::Asked(After::Draft(of, _)) => {
                let wanted = self.composers.unanswered(&of);
                self.want(wanted);
            }
            Lost::Asked(After::Unlock) => {
                self.login
                    .refused(Act::Unlock.at(Moment::NotKnown).to_owned());
            }
            Lost::Asked(After::Submitted { prompt, .. }) => {
                self.finish_submitted(prompt, Some(Act::Other.at(Moment::NotKnown)));
                self.say(Level::Error, Act::Other.at(Moment::NotKnown));
            }
            Lost::Asked(after) => {
                let act = match after {
                    After::Voice(Some(_)) => Act::JoinVoice,
                    After::Voice(None) => Act::LeaveVoice,
                    After::Link => Act::OpenLink,
                    After::Draft(..) => Act::Send,
                    After::Unlock => Act::Unlock,
                    After::Nothing
                    | After::Submitted { .. }
                    | After::Say(_)
                    | After::Thread(_)
                    | After::Post(_)
                    | After::Invite
                    | After::Found
                    | After::Group
                    | After::Community
                    | After::Joined
                    | After::Session => Act::Other,
                };
                self.say(Level::Error, act.at(Moment::NotKnown));
            }
            Lost::Page(page) => self.page_failed(&page, fault::BROKE),
            Lost::Picture(attachment) => {
                let why = crate::words::message::PICTURE_UNREADABLE.to_owned();
                self.store.pictures.arrived(&attachment, Err(why));
            }
            Lost::Quiet => {}
        }
    }

    /// Have the pictures decoded that the frame just drawn went without.
    pub(super) fn ask_pictures(&mut self) {
        let Ok(client) = self.attached.host() else {
            return;
        };
        let client = Arc::clone(client);
        let ground = self.theme.rgb(crate::tokens::Token::Ground);
        for want in self.store.pictures.take_wanted() {
            self.jobs.picture(&client, want, ground);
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
            None => self.say(Level::Warning, fault::NO_DEFAULT_COMMUNITY),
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
