//! The threads the user follows: their own choice, and the Threads view's
//! pages.

use rekindle_channel::ChannelMessagingDeps as _;
use rekindle_db::repo::followed_threads::{self, Decision};
use rekindle_db::repo::{history_epochs, read_positions};
use rekindle_ipc::protocol::following::{ThreadFollow, ThreadsFollowed};
use rekindle_ipc::protocol::{Answer, FollowingRequest, Handle, IpcResponse, Refusal};
use rekindle_types::history_place::HistoryPage;
use rekindle_types::subscription_events::{ConversationRef, SubscriptionEvent, WorkspaceEvent};
use rekindle_types::thread::FollowedThread;

use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;
use crate::host::adapters::channel::HostChannel;

/// Route one request about followed threads: the router's one arm for the
/// domain. What we follow is stored here only, so it needs no network.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: FollowingRequest,
) -> IpcResponse {
    match state.queryable() {
        Ok(()) => request.route(&Following { ctx }).await,
        Err(refused) => refused.into(),
    }
}

/// What answers every request about followed threads.
struct Following<'a> {
    ctx: &'a DaemonContext,
}

fn storage(e: &impl std::fmt::Display) -> Refusal {
    Refusal::new(500, format!("followed threads: {e}"))
}

impl Handle<ThreadFollow> for Following<'_> {
    async fn handle(&self, request: ThreadFollow) -> Answer<ThreadFollow> {
        let ThreadFollow {
            community,
            thread_id,
            following,
        } = request;
        let community = self.ctx.resolve_community(&community)?.anchor;
        HostChannel::new(self.ctx)
            .thread_parent(&community, &thread_id)
            .map_err(|_| Refusal::new(404, "thread not found"))?;
        let (db, owner) = self.ctx.require_identity()?;
        let decision = if following {
            Decision::Follow
        } else {
            Decision::Unfollow
        };
        let now = self.ctx.clock.now_ms();
        let named = (community.clone(), thread_id.clone());
        let changed = db
            .call(move |conn| {
                let thread = (named.0.as_str(), named.1.as_str());
                followed_threads::decide(conn, &owner, thread, decision, now)
            })
            .await
            .map_err(|e| storage(&e))?;
        if changed {
            self.ctx.publish_event(SubscriptionEvent::Workspace(
                WorkspaceEvent::ThreadFollowChanged {
                    community,
                    thread_id,
                    following,
                },
            ));
        }
        Ok(())
    }
}

impl Handle<ThreadsFollowed> for Following<'_> {
    async fn handle(&self, request: ThreadsFollowed) -> Answer<ThreadsFollowed> {
        let ThreadsFollowed { limit, before } = request;
        let (db, owner) = self.ctx.require_identity()?;
        let read = db
            .call(move |conn| {
                let Some(open) = history_epochs::open(conn, &owner, before)? else {
                    return Ok(None);
                };
                let mut threads = Vec::new();
                for followed in followed_threads::page(conn, &owner, open.before.as_ref(), limit)? {
                    let unread = read_positions::unread(conn, &owner, &followed.thread)?;
                    threads.push((followed, unread));
                }
                Ok(Some((open.epoch, threads)))
            })
            .await
            .map_err(|e| storage(&e))?;
        let Some((epoch, threads)) = read else {
            return Ok(HistoryPage::Reset);
        };
        let host = HostChannel::new(self.ctx);
        let mut messages = Vec::with_capacity(threads.len());
        // A page of history is oldest first, whatever it lists.
        for (followed, unread) in threads.into_iter().rev() {
            let ConversationRef::Thread { community, thread } = followed.thread else {
                continue;
            };
            let name = match host.thread_state(&community, &thread) {
                Some(state) => Some(rekindle_channel::thread_title(&host, &state).await),
                None => None,
            };
            messages.push(FollowedThread {
                community,
                thread_id: thread,
                name,
                place: followed.last_reply,
                unread,
            });
        }
        Ok(HistoryPage::Messages { epoch, messages })
    }
}
