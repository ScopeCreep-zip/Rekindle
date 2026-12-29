//! The threads the user follows: their own choice, and the Threads view's
//! pages.

use rekindle_channel::ChannelMessagingDeps as _;
use rekindle_db::repo::followed_threads::{self, Decision};
use rekindle_db::repo::{history_epochs, read_positions};
use rekindle_ipc::protocol::{FollowingRequest, IpcResponse};
use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use rekindle_types::subscription_events::{ConversationRef, SubscriptionEvent, WorkspaceEvent};
use rekindle_types::thread::FollowedThread;

use super::{state_error, DaemonContext};
use crate::daemon::DaemonState;
use crate::host::adapters::channel::HostChannel;

/// Answer one request about followed threads.
pub(crate) async fn handle(
    ctx: &DaemonContext,
    state: DaemonState,
    request: FollowingRequest,
) -> IpcResponse {
    // What we follow is stored here only, so it needs no network.
    if !state.can_query() {
        return state_error(state, "query");
    }
    let answered = match request {
        FollowingRequest::ThreadFollow {
            community,
            thread_id,
            following,
        } => follow(ctx, &community, thread_id, following).await,
        FollowingRequest::ThreadsFollowed { limit, before } => page(ctx, limit, before).await,
    };
    answered.unwrap_or_else(|refused| refused)
}

fn storage(e: &impl std::fmt::Display) -> IpcResponse {
    IpcResponse::error(500, format!("followed threads: {e}"))
}

async fn follow(
    ctx: &DaemonContext,
    community: &str,
    thread_id: String,
    following: bool,
) -> Result<IpcResponse, IpcResponse> {
    let community = ctx.resolve_community(community)?.anchor;
    HostChannel::new(ctx)
        .thread_parent(&community, &thread_id)
        .map_err(|_| IpcResponse::error(404, "thread not found"))?;
    let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
    let decision = if following {
        Decision::Follow
    } else {
        Decision::Unfollow
    };
    let now = ctx.clock.now_ms();
    let named = (community.clone(), thread_id.clone());
    let changed = db
        .call(move |conn| {
            let thread = (named.0.as_str(), named.1.as_str());
            followed_threads::decide(conn, &owner, thread, decision, now)
        })
        .await
        .map_err(|e| storage(&e))?;
    if changed {
        ctx.publish_event(SubscriptionEvent::Workspace(
            WorkspaceEvent::ThreadFollowChanged {
                community,
                thread_id,
                following,
            },
        ));
    }
    Ok(IpcResponse::ok(&()))
}

async fn page(
    ctx: &DaemonContext,
    limit: u32,
    before: Option<HistoryCursor>,
) -> Result<IpcResponse, IpcResponse> {
    let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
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
        return Ok(IpcResponse::ok(&HistoryPage::<FollowedThread>::Reset));
    };
    let host = HostChannel::new(ctx);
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
    Ok(IpcResponse::ok(&HistoryPage::Messages { epoch, messages }))
}
