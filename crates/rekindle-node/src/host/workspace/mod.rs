//! The unlocked identity's sessions. The Host is their one writer: it applies
//! changes in the order they come, tells every client, and saves them
//! ([`saver`]). They exist while the identity is unlocked.

mod saver;

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rekindle_db::repo::workspaces::{self as repo, Loaded, NewCopy};
use rekindle_ipc::protocol::{ChangeAnswer, IpcResponse, SessionEntry};
use rekindle_ipc::ConnId;
use rekindle_lifecycle::SessionScope;
use rekindle_types::subscription_events::{
    FriendEvent, MembershipEvent, NotificationEvent, StreamFrame, SubscriptionEvent, WorkspaceEvent,
};
use rekindle_workspace::arrangement::{Arrangement, ClientId};
use rekindle_workspace::session::{Op, Session, SessionId, SessionName};
use rekindle_workspace::target::{Community, Peer};
use rekindle_workspace::workspace::{Change, Refused, Workspace};
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::daemon::dispatch::DaemonContext;
use saver::Saver;

/// The most sessions one identity keeps, the deleted ones included.
const MAX_SESSIONS: usize = 64;

/// How long a deleted session can be opened again. Firefox keeps closed
/// windows as long (`browser.sessionstore.cleanup.forget_closed_after`).
const KEEP_DELETED: Duration = Duration::from_hours(14 * 24);

/// What the first session is called.
const FIRST_SESSION: &str = "main";

/// Why a request about sessions was refused. Nothing has changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SessionError {
    #[error("there is no such session")]
    NoSuchSession,
    #[error("that session was deleted")]
    Deleted,
    #[error("that session is not deleted")]
    NotDeleted,
    #[error("another session has that name")]
    NameTaken,
    #[error("no more than {MAX_SESSIONS} sessions can be kept")]
    TooMany,
    #[error(transparent)]
    Refused(#[from] Refused),
}

impl From<SessionError> for IpcResponse {
    fn from(error: SessionError) -> Self {
        let code = match error {
            SessionError::NoSuchSession => 404,
            SessionError::Deleted => 410,
            SessionError::NotDeleted
            | SessionError::NameTaken
            | SessionError::TooMany
            | SessionError::Refused(_) => 409,
        };
        Self::error(code, error.to_string())
    }
}

struct Held {
    workspace: Workspace,
    /// When it was deleted (ms).
    deleted_at: Option<u64>,
    saver: Saver,
}

impl Held {
    fn session(&self) -> &Session {
        self.workspace.session()
    }

    fn entry(&self) -> SessionEntry {
        let session = self.session();
        SessionEntry {
            id: session.id().clone(),
            name: session.name().clone(),
            revision: session.revision(),
            deleted: self.deleted_at.is_some(),
            shows: session.conversations(),
        }
    }
}

/// The sessions, oldest first. Empty while locked.
#[derive(Default)]
pub(crate) struct Workspaces {
    held: Mutex<Vec<Held>>,
    /// Something is to be saved.
    changed: Notify,
}

fn position(held: &[Held], id: &SessionId) -> Result<usize, SessionError> {
    held.iter()
        .position(|held| held.session().id() == id)
        .ok_or(SessionError::NoSuchSession)
}

fn live(held: &[Held], id: &SessionId) -> Result<usize, SessionError> {
    let at = position(held, id)?;
    if held[at].deleted_at.is_some() {
        return Err(SessionError::Deleted);
    }
    Ok(at)
}

/// Two sessions with one name could not be told apart in the session bar.
fn name_is_free(held: &[Held], name: &SessionName, except: &SessionId) -> Result<(), SessionError> {
    let taken = held.iter().any(|held| {
        held.deleted_at.is_none() && held.session().id() != except && held.session().name() == name
    });
    if taken {
        return Err(SessionError::NameTaken);
    }
    Ok(())
}

/// The client a change comes from, by its connection. The desktop is one.
const fn client(conn: ConnId) -> ClientId {
    match conn {
        ConnId::Shell => ClientId(0),
        ConnId::Bus(id) => ClientId(id.saturating_add(1)),
    }
}

impl DaemonContext {
    /// Every session, oldest first.
    pub(crate) fn sessions(&self) -> Vec<SessionEntry> {
        self.workspaces
            .held
            .lock()
            .iter()
            .map(Held::entry)
            .collect()
    }

    /// The session `id` as it is now.
    pub(crate) fn workspace(&self, id: &SessionId) -> Result<Workspace, SessionError> {
        let held = self.workspaces.held.lock();
        live(&held, id).map(|at| held[at].workspace.clone())
    }

    /// Make a session called `name`.
    pub(crate) fn create_session(&self, name: SessionName) -> Result<SessionEntry, SessionError> {
        let mut held = self.workspaces.held.lock();
        if held.len() >= MAX_SESSIONS {
            return Err(SessionError::TooMany);
        }
        let id = self.session_id();
        name_is_free(&held, &name, &id)?;
        let entry = self.add_session(&mut held, id, name);
        self.publish_event(SubscriptionEvent::Workspace(
            WorkspaceEvent::SessionListStale,
        ));
        Ok(entry)
    }

    /// Apply `change` to the session `id`, asked for over `conn`.
    pub(crate) fn change_session(
        &self,
        id: &SessionId,
        change: Change,
        conn: ConnId,
    ) -> Result<ChangeAnswer, SessionError> {
        let mut held = self.workspaces.held.lock();
        let at = live(&held, id)?;
        if let Change::Session(Op::Rename(name)) = &change {
            name_is_free(&held, name, id)?;
        }
        let changed = held[at].workspace.apply(change, client(conn))?;
        self.put(&mut held[at], changed.workspace.clone());
        Ok(ChangeAnswer {
            workspace: changed.workspace,
            opened: changed.opened,
        })
    }

    /// Delete the session `id`. It can be opened again for [`KEEP_DELETED`].
    /// When it was the last one, another first session takes its place.
    pub(crate) fn delete_session(&self, id: &SessionId) -> Result<(), SessionError> {
        let mut held = self.workspaces.held.lock();
        let at = live(&held, id)?;
        held[at].deleted_at = Some(self.clock.now_ms());
        self.to_save(&mut held[at]);
        self.keep_one(&mut held);
        self.publish_event(SubscriptionEvent::Workspace(
            WorkspaceEvent::SessionListStale,
        ));
        Ok(())
    }

    /// Open the deleted session `id` again.
    pub(crate) fn reopen_session(&self, id: &SessionId) -> Result<SessionEntry, SessionError> {
        let mut held = self.workspaces.held.lock();
        let at = position(&held, id)?;
        if held[at].deleted_at.is_none() {
            return Err(SessionError::NotDeleted);
        }
        name_is_free(&held, held[at].session().name(), id)?;
        held[at].deleted_at = None;
        self.to_save(&mut held[at]);
        self.publish_event(SubscriptionEvent::Workspace(
            WorkspaceEvent::SessionListStale,
        ));
        Ok(held[at].entry())
    }

    /// Replace a session with its next revision and tell every client, while
    /// its lock is held, so that events come in the order of the revisions.
    /// The clients that show another session learn what its entry says.
    fn put(&self, held: &mut Held, workspace: Workspace) {
        let listed = |held: &Held| {
            let session = held.session();
            (session.name().clone(), session.conversations())
        };
        let before = listed(held);
        held.workspace = workspace;
        if listed(held) != before {
            self.publish_event(SubscriptionEvent::Workspace(
                WorkspaceEvent::SessionListStale,
            ));
        }
        self.to_save(held);
        self.publish_event(SubscriptionEvent::Workspace(
            WorkspaceEvent::SessionChanged {
                session: held.session().id().as_str().to_owned(),
                revision: held.session().revision().0,
            },
        ));
    }

    fn to_save(&self, held: &mut Held) {
        held.saver.changed(Instant::now());
        self.workspaces.changed.notify_one();
    }

    /// Apply `op` to every session it concerns, the deleted ones too.
    fn change_all(&self, op: &Op) {
        let mut held = self.workspaces.held.lock();
        for held in held.iter_mut() {
            let change = Change::Session(op.clone());
            // A refusal means that this session does not show it.
            if let Ok(changed) = held.workspace.apply(change, client(ConnId::Shell)) {
                self.put(held, changed.workspace);
            }
        }
    }

    fn session_id(&self) -> SessionId {
        let mut random = [0_u8; 16];
        self.rng.fill(&mut random);
        SessionId::try_from(hex::encode(random)).expect("16 bytes as hex are a session id")
    }

    fn add_session(&self, held: &mut Vec<Held>, id: SessionId, name: SessionName) -> SessionEntry {
        let mut new = Held {
            workspace: Workspace::new(Session::new(id, name), &Arrangement::default()),
            deleted_at: None,
            saver: Saver::default(),
        };
        self.to_save(&mut new);
        let entry = new.entry();
        held.push(new);
        entry
    }

    /// There is always a session to attach to.
    fn keep_one(&self, held: &mut Vec<Held>) {
        if held.iter().all(|held| held.deleted_at.is_some()) {
            let name = SessionName::try_from(FIRST_SESSION.to_owned())
                .expect("the first session's name is a session name");
            let id = self.session_id();
            self.add_session(held, id, name);
        }
    }
}

/// Read `owner`'s sessions and keep them saved for as long as `scope` runs.
///
/// # Errors
/// The storage failed. A session that cannot be read is not an error: the user
/// is told, and the others open.
pub(crate) async fn start(
    ctx: &DaemonContext,
    scope: &Arc<SessionScope>,
    owner: &str,
) -> Result<(), String> {
    let db = ctx.db.current().map_err(|e| format!("sessions: {e}"))?;
    let now = ctx.clock.now_ms();
    let keep = u64::try_from(KEEP_DELETED.as_millis()).unwrap_or(u64::MAX);
    let key = owner.to_owned();
    let stored = db
        .call(move |conn| {
            repo::forget_closed(conn, &key, now.saturating_sub(keep))?;
            let stored = repo::all::<Workspace>(conn, &key)?;
            for lost in stored.iter().filter(|stored| stored.loaded.is_none()) {
                repo::remove(conn, &key, &lost.session_id)?;
            }
            Ok(stored)
        })
        .await
        .map_err(|e| format!("sessions: {e}"))?;

    let lost = stored.iter().filter(|s| s.loaded.is_none()).count();
    let recovered = stored
        .iter()
        .filter(|s| {
            matches!(
                &s.loaded,
                Some(Loaded {
                    recovered: true,
                    ..
                })
            )
        })
        .count();
    let mut sessions: Vec<Held> = stored
        .into_iter()
        .filter_map(|stored| {
            stored.loaded.map(|loaded| Held {
                workspace: loaded.state,
                deleted_at: stored.closed_at,
                saver: Saver::default(),
            })
        })
        .collect();
    ctx.keep_one(&mut sessions);
    *ctx.workspaces.held.lock() = sessions;
    tell_damage(ctx, recovered, lost);

    let Some(host) = ctx.this.upgrade() else {
        return Ok(());
    };
    let owner = owner.to_owned();
    scope
        .spawn_with_token("sessions", move |stop| run(host, owner, stop))
        .map_err(|e| e.to_string())
}

/// Say which layouts did not come back as they were, for as long as the
/// identity is unlocked.
fn tell_damage(ctx: &DaemonContext, recovered: usize, lost: usize) {
    let alert = |title: &str, body: String| {
        ctx.publish_standing(SubscriptionEvent::Notification(
            NotificationEvent::SystemAlert {
                id: ctx.alert_id(),
                title: title.into(),
                subject: None,
                body,
            },
        ));
    };
    if recovered > 0 {
        alert(
            "An earlier layout was restored",
            format!(
                "The last saved copy of {recovered} session(s) was damaged. The copy before it \
                 was opened instead, so the last changes to what was open may be missing."
            ),
        );
    }
    if lost > 0 {
        alert(
            "A session could not be restored",
            format!(
                "Both saved copies of {lost} session(s) were damaged. No message or draft is \
                 lost; only which panes were open and where."
            ),
        );
    }
}

/// Forget the sessions: the identity is locked. Their last changes were saved
/// when the unlock's scope stopped.
pub(crate) fn forget(ctx: &DaemonContext) {
    ctx.workspaces.held.lock().clear();
}

/// Save what changed, and follow what happens to the communities and friends
/// the sessions show. Everything is saved before it returns.
async fn run(ctx: Arc<DaemonContext>, owner: String, stop: CancellationToken) {
    let mut events = ctx.journal.subscribe_internal();
    loop {
        let due = {
            let held = ctx.workspaces.held.lock();
            held.iter().filter_map(|held| held.saver.due()).min()
        };
        tokio::select! {
            biased;
            () = stop.cancelled() => break,
            () = sleep_until(due) => save(&ctx, &owner, Some(Instant::now())).await,
            () = ctx.workspaces.changed.notified() => {}
            frame = events.next() => match frame {
                Some(StreamFrame::Event(sequenced)) => follow(&ctx, &sequenced.event),
                Some(_) => {}
                // It fell behind: what it missed leaves at most a pane that
                // says its target is gone.
                None => events = ctx.journal.subscribe_internal(),
            },
        }
    }
    save(&ctx, &owner, None).await;
}

async fn sleep_until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due).await,
        None => std::future::pending().await,
    }
}

/// Save the sessions due at `by`, or every one with something to save.
async fn save(ctx: &DaemonContext, owner: &str, by: Option<Instant>) {
    let to_save: Vec<(Workspace, Option<u64>)> = {
        let mut held = ctx.workspaces.held.lock();
        held.iter_mut()
            .filter(|held| {
                held.saver
                    .due()
                    .is_some_and(|due| by.is_none_or(|by| due <= by))
            })
            .map(|held| {
                held.saver.started(Instant::now());
                (held.workspace.clone(), held.deleted_at)
            })
            .collect()
    };
    for (workspace, closed_at) in to_save {
        let id = workspace.session().id().clone();
        let saved = save_one(ctx, owner, workspace, closed_at).await;
        if let Err(e) = &saved {
            tracing::error!(error = %e, "a session was not saved");
        }
        let mut held = ctx.workspaces.held.lock();
        if let Ok(at) = position(&held, &id) {
            held[at].saver.finished(Instant::now(), saved.is_ok());
        }
    }
}

async fn save_one(
    ctx: &DaemonContext,
    owner: &str,
    workspace: Workspace,
    closed_at: Option<u64>,
) -> Result<(), String> {
    let db = ctx.db.current().map_err(|e| e.to_string())?;
    let (owner, now) = (owner.to_owned(), ctx.clock.now_ms());
    db.call(move |conn| {
        let session = workspace.session();
        let copy = NewCopy {
            session_id: session.id().as_str(),
            revision: session.revision().0,
            state: &workspace,
            closed_at,
        };
        repo::save(conn, &owner, &copy, now)
    })
    .await
    .map_err(|e| e.to_string())
}

/// A community we left is closed everywhere, and a friend's conversation goes
/// on under their new key. Being removed changes nothing here: the panes stay
/// and say so.
fn follow(ctx: &DaemonContext, event: &SubscriptionEvent) {
    match event {
        SubscriptionEvent::Membership(
            MembershipEvent::Forgotten { community, .. }
            | MembershipEvent::JoinWithdrawn { community, .. },
        ) => {
            if let Ok(community) = Community::try_from(community.clone()) {
                ctx.change_all(&Op::Forget(community));
            }
        }
        SubscriptionEvent::Friend(FriendEvent::KeyChanged { peer_key, new_key }) => {
            if let (Ok(from), Ok(to)) = (
                Peer::try_from(peer_key.clone()),
                Peer::try_from(new_key.clone()),
            ) {
                ctx.change_all(&Op::Rekey { from, to });
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
