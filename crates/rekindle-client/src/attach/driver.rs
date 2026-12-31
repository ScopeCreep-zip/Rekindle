//! The one place that performs the connection machine's effects, for every
//! frontend. A frontend holds one [`Attached`], waits on [`Attached::next`]
//! beside its keys, and draws [`Attached::attachment`].

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use rekindle_ipc::message::NodeTime;
use rekindle_ipc::protocol::{ChangeAnswer, IpcRequest, SessionEntry, WorkspaceRequest};
use rekindle_types::subscription_events::{StreamFrame, SubscriptionEvent, WorkspaceEvent};
use rekindle_workspace::layout::PaneId;
use rekindle_workspace::session::{Revision, SessionId};
use rekindle_workspace::workspace::{Change, Workspace};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};

use super::{Attachment, Attempt, Blocked, Effect, Event, Next, Refused, Stage, State};
use crate::spawn::OtherBuild;
use crate::{ClientError, DaemonClient};

/// How often a locked client asks whether it is let in. It has no event to
/// wait for: the Host refuses a subscription to a client it has not cleared.
const UNLOCK_POLL: Duration = Duration::from_secs(1);

type Connecting = Pin<Box<dyn Future<Output = Result<DaemonClient, ClientError>> + Send>>;

/// How a link is made: [`DaemonClient::connect`], or starting the daemon first
/// ([`crate::spawn::connect_or_spawn`]). It is told what becomes of a daemon
/// of another build.
pub type Connector = Arc<dyn Fn(OtherBuild) -> Connecting + Send + Sync>;

/// What a frontend acts on.
#[derive(Debug)]
pub enum Update {
    /// The attachment changed: draw it.
    Attachment,
    /// Drop every name, message and draft from the screen and from memory,
    /// before anything else.
    Clear,
    /// News from the Host, while the session is live.
    Event(Box<SubscriptionEvent>),
    /// A change this client asked for was accepted and opened these panes.
    Opened(Vec<PaneId>),
    /// A change this client asked for was not made, and why.
    NotChanged(ClientError),
}

struct Link {
    client: Arc<DaemonClient>,
    frames: mpsc::Receiver<StreamFrame>,
    /// Events come from now on. A reset ends that.
    subscribed: bool,
}

/// A finished job.
enum Done {
    Opened {
        event: Event,
        attempt: Attempt,
        /// The link it made, when it had to and the link is good.
        link: Option<Link>,
        failure: Option<String>,
    },
    Event(Event),
    Changed(Attempt, Result<ChangeAnswer, ClientError>),
}

/// A frontend's attachment to a session, running.
pub struct Attached {
    attachment: Attachment,
    connect: Connector,
    /// What the next link made does with a daemon of another build: it is
    /// replaced when a person started this frontend or asked to try again,
    /// and only then.
    other_build: OtherBuild,
    link: Option<Link>,
    /// The node's time by the newest link, kept when that link is gone.
    time: Option<Arc<NodeTime>>,
    jobs: JoinSet<Done>,
    /// The job that opens. Frames wait while it runs, so that none is taken
    /// before the state it belongs to.
    opening: Option<AbortHandle>,
    /// Changes the user asked for, made one after the other in that order.
    changes: VecDeque<Change>,
    changing: bool,
    updates: VecDeque<Update>,
    failure: Option<String>,
}

impl Attached {
    /// Attach to `session`, or to the first one there is.
    #[must_use]
    pub fn new(session: Option<SessionId>, connect: Connector) -> Self {
        let first = Attachment::new(session);
        let mut attached = Self {
            attachment: first.next.clone(),
            connect,
            other_build: OtherBuild::Replace,
            link: None,
            time: None,
            jobs: JoinSet::new(),
            opening: None,
            changes: VecDeque::new(),
            changing: false,
            updates: VecDeque::new(),
            failure: None,
        };
        attached.take(first);
        attached
    }

    #[must_use]
    pub const fn attachment(&self) -> &Attachment {
        &self.attachment
    }

    /// Exact connection failure, including both peers' build provenance when available.
    #[must_use]
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// The Host, for requests about anything but the session's own changes.
    ///
    /// # Errors
    /// The session is not live, and why.
    pub fn host(&self) -> Result<&Arc<DaemonClient>, Blocked> {
        self.attachment.changeable()?;
        self.link
            .as_ref()
            .map(|link| &link.client)
            .ok_or(Blocked::NotCurrent)
    }

    /// The link, for unlocking: it is there while the attachment is locked.
    #[must_use]
    pub fn link(&self) -> Option<&Arc<DaemonClient>> {
        self.link.as_ref().map(|link| &link.client)
    }

    /// The node's time now, in epoch milliseconds, also while there is no
    /// link; `None` until a node answered.
    #[must_use]
    pub fn now_ms(&self) -> Option<u64> {
        Some(self.time.as_ref()?.now()?.wall_ms)
    }

    /// The user picked a session, asked to try again, or leaves.
    pub fn step(&mut self, event: Event) {
        if event == Event::Retry {
            self.other_build = OtherBuild::Replace;
        }
        let next = self.attachment.clone().step(event);
        self.take(next);
    }

    /// Ask for `change`. Its answer comes as [`Update::Opened`] or
    /// [`Update::NotChanged`].
    ///
    /// # Errors
    /// It cannot be asked for now, and why.
    pub fn change(&mut self, change: Change) -> Result<(), Blocked> {
        self.host()?;
        self.changes.push_back(change);
        self.send_change();
        Ok(())
    }

    /// The next thing to act on. Dropping this future loses nothing.
    pub async fn next(&mut self) -> Update {
        loop {
            if let Some(update) = self.updates.pop_front() {
                return update;
            }
            let listening = self.opening.is_none();
            tokio::select! {
                biased;
                Some(done) = self.jobs.join_next() => match done {
                    Ok(done) => self.finished(done),
                    Err(e) if e.is_cancelled() => {}
                    Err(e) => std::panic::resume_unwind(e.into_panic()),
                },
                frame = next_frame(&mut self.link), if listening => self.received(frame),
            }
        }
    }

    fn take(&mut self, next: Next) {
        self.attachment = next.next;
        if !matches!(self.attachment.state(), State::Live { .. }) {
            // A layout made for what is no longer shown is not sent later.
            self.changes.clear();
        }
        for effect in next.effects {
            self.perform(effect);
        }
        self.updates.push_back(Update::Attachment);
    }

    fn perform(&mut self, effect: Effect) {
        match effect {
            Effect::Open {
                attempt,
                session,
                after,
            } => {
                self.stop_opening();
                let held = self
                    .link
                    .as_ref()
                    .map(|link| (Arc::clone(&link.client), link.subscribed));
                let other_build = std::mem::replace(&mut self.other_build, OtherBuild::Leave);
                let connect = Arc::clone(&self.connect);
                let connect = move || connect(other_build);
                let opening = open(connect, held, attempt, session, after);
                self.opening = Some(self.jobs.spawn(opening));
            }
            Effect::Read { attempt, session } => {
                let Some(client) = self.link().cloned() else {
                    return;
                };
                self.jobs
                    .spawn(async move { Done::Event(read(&client, attempt, session).await) });
            }
            Effect::AwaitUnlock(attempt) => {
                let Some(client) = self.link().cloned() else {
                    return;
                };
                self.jobs
                    .spawn(async move { Done::Event(until_let_in(&client, attempt).await) });
            }
            Effect::Clear => {
                // What was waiting to be handled is dropped too.
                self.updates.clear();
                self.updates.push_back(Update::Clear);
            }
            Effect::Close => {
                self.stop_opening();
                self.link = None;
                self.jobs.abort_all();
                self.changing = false;
            }
        }
    }

    fn stop_opening(&mut self) {
        if let Some(job) = self.opening.take() {
            job.abort();
        }
    }

    fn finished(&mut self, done: Done) {
        match done {
            Done::Opened {
                event,
                attempt,
                link,
                failure,
            } => {
                if attempt != self.attachment.attempt() {
                    return;
                }
                self.opening = None;
                self.failure = failure;
                if matches!(event, Event::Failed(..)) {
                    self.link = None;
                } else if let Some(link) = link {
                    self.time = Some(link.client.node_time());
                    self.link = Some(link);
                } else if let (Event::Current(..), Some(link)) = (&event, &mut self.link) {
                    link.subscribed = true;
                }
                self.step(event);
            }
            Done::Event(event) => self.step(event),
            Done::Changed(attempt, answer) => self.changed(attempt, answer),
        }
    }

    fn changed(&mut self, attempt: Attempt, answer: Result<ChangeAnswer, ClientError>) {
        self.changing = false;
        match answer {
            Ok(answer) => {
                self.step(Event::Current(attempt, answer.workspace));
                if attempt == self.attachment.attempt() {
                    self.updates.push_back(Update::Opened(answer.opened));
                }
            }
            Err(ClientError::ConnectionLost { .. }) => self.step(Event::Lost(attempt)),
            Err(e) => self.updates.push_back(Update::NotChanged(e)),
        }
        self.send_change();
    }

    fn send_change(&mut self) {
        if self.changing {
            return;
        }
        let (Ok(client), Ok(session)) = (self.host(), self.attachment.changeable()) else {
            return;
        };
        let (client, session) = (Arc::clone(client), session.clone());
        let Some(change) = self.changes.pop_front() else {
            return;
        };
        let attempt = self.attachment.attempt();
        self.changing = true;
        self.jobs.spawn(async move {
            let request = WorkspaceRequest::Change { session, change };
            Done::Changed(attempt, ask(&client, request).await)
        });
    }

    fn received(&mut self, frame: Option<StreamFrame>) {
        let attempt = self.attachment.attempt();
        match frame {
            None => {
                self.link = None;
                self.step(Event::Lost(attempt));
            }
            Some(StreamFrame::InvalidSession) => {
                if let Some(link) = &mut self.link {
                    link.subscribed = false;
                }
                self.step(Event::Reset(attempt));
            }
            Some(StreamFrame::HostStopping { reason }) => self.step(Event::Stopping(reason)),
            Some(StreamFrame::Resumed(_)) => {}
            Some(StreamFrame::Event(sequenced)) => self.news(sequenced.event),
        }
    }

    fn news(&mut self, event: SubscriptionEvent) {
        if !matches!(self.attachment.state(), State::Live { .. }) {
            return;
        }
        match &event {
            SubscriptionEvent::Workspace(WorkspaceEvent::SessionChanged { session, revision }) => {
                if let Ok(session) = SessionId::try_from(session.clone()) {
                    self.step(Event::Changed(session, Revision(*revision)));
                }
            }
            SubscriptionEvent::Workspace(WorkspaceEvent::SessionListStale) => {
                self.step(Event::ListChanged);
            }
            _ => {}
        }
        self.updates.push_back(Update::Event(Box::new(event)));
    }
}

/// The next frame of `link`; `None` once it closed. Without a link there is
/// nothing to wait for.
async fn next_frame(link: &mut Option<Link>) -> Option<StreamFrame> {
    match link {
        Some(link) => link.frames.recv().await,
        None => std::future::pending().await,
    }
}

async fn open(
    connect: impl Fn() -> Connecting,
    held: Option<(Arc<DaemonClient>, bool)>,
    attempt: Attempt,
    session: Option<SessionId>,
    after: Duration,
) -> Done {
    tokio::time::sleep(after).await;
    let mut link = None;
    let mut failure = None;
    let event = match steps(&connect, held, &mut link, session).await {
        Ok(workspace) => Event::Current(attempt, workspace),
        Err((stage, e)) => {
            failure = Some(e.to_string());
            refusal(&e).map_or(Event::Failed(attempt, stage), |refused| {
                Event::Refused(attempt, refused)
            })
        }
    };
    Done::Opened {
        event,
        attempt,
        link,
        failure,
    }
}

/// Connect, subscribe, read: each only when it is still to do. The
/// subscription comes first, so no change falls between it and the copy read.
async fn steps(
    connect: &impl Fn() -> Connecting,
    held: Option<(Arc<DaemonClient>, bool)>,
    link: &mut Option<Link>,
    session: Option<SessionId>,
) -> Result<Workspace, (Stage, ClientError)> {
    let (client, subscribed) = if let Some(held) = held {
        held
    } else {
        let client = Arc::new(connect().await.map_err(|e| (Stage::Connecting, e))?);
        let frames = client.take_event_receiver().ok_or((
            Stage::Connecting,
            ClientError::Protocol("a new link has no event stream"),
        ))?;
        *link = Some(Link {
            client: Arc::clone(&client),
            frames,
            subscribed: false,
        });
        (client, false)
    };
    if !subscribed {
        client
            .subscribe_all(None)
            .await
            .map_err(|e| (Stage::Subscribing, e))?;
        if let Some(link) = link {
            link.subscribed = true;
        }
    }
    let reading = |e| (Stage::ReadingSession, e);
    let session = match session {
        Some(session) => session,
        None => first_session(&client).await.map_err(reading)?,
    };
    ask(&client, WorkspaceRequest::Get { session })
        .await
        .map_err(reading)
}

async fn first_session(client: &DaemonClient) -> Result<SessionId, ClientError> {
    let sessions: Vec<SessionEntry> = ask(client, WorkspaceRequest::List).await?;
    sessions
        .into_iter()
        .find(|session| !session.deleted)
        .map(|session| session.id)
        .ok_or(ClientError::Protocol("the Host has no session"))
}

async fn read(client: &DaemonClient, attempt: Attempt, session: SessionId) -> Event {
    match ask(client, WorkspaceRequest::Get { session }).await {
        Ok(workspace) => Event::Current(attempt, workspace),
        Err(e) => refusal(&e).map_or(Event::Failed(attempt, Stage::ReadingSession), |refused| {
            Event::Refused(attempt, refused)
        }),
    }
}

/// Wait until the Host answers this client about sessions again.
async fn until_let_in(client: &DaemonClient, attempt: Attempt) -> Event {
    loop {
        tokio::time::sleep(UNLOCK_POLL).await;
        match ask::<Vec<SessionEntry>>(client, WorkspaceRequest::List).await {
            Ok(_) => return Event::Unlocked(attempt),
            Err(ClientError::ConnectionLost { .. }) => return Event::Lost(attempt),
            Err(_) => {}
        }
    }
}

async fn ask<T: serde::de::DeserializeOwned>(
    client: &DaemonClient,
    request: WorkspaceRequest,
) -> Result<T, ClientError> {
    client.ask_as(IpcRequest::Workspace(request)).await
}

/// What the Host's answer means for the attachment; `None` when trying again
/// may help.
const fn refusal(error: &ClientError) -> Option<Refused> {
    match error {
        ClientError::BuildMismatch { .. } => Some(Refused::OtherBuild),
        ClientError::StaleDaemon { .. } => Some(Refused::StaleDaemon),
        ClientError::Daemon { code, .. } => match code {
            // Not cleared, or no identity is unlocked.
            403 | 423 => Some(Refused::Locked),
            404 | 410 => Some(Refused::NoSession),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
