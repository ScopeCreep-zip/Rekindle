//! Unsent text: one draft for each conversation, stored by the Host and shared
//! by every terminal and window.

use rekindle_db::repo::drafts;
use rekindle_ipc::protocol::{DraftRequest, IpcResponse};
use rekindle_types::draft::{Draft, DraftSaved};
use rekindle_types::subscription_events::{ConversationRef, SubscriptionEvent, WorkspaceEvent};

use super::{state_error, DaemonContext};
use crate::daemon::DaemonState;

/// Answer one request about drafts.
pub(crate) async fn handle(
    ctx: &DaemonContext,
    state: DaemonState,
    request: DraftRequest,
) -> IpcResponse {
    // A draft is stored here only, so it needs no network.
    if !state.can_query() {
        return state_error(state, "query");
    }
    let answered = match request {
        DraftRequest::DraftList => list(ctx).await,
        DraftRequest::DraftGet { conversation } => get(ctx, conversation).await,
        DraftRequest::DraftSave {
            conversation,
            from,
            draft,
        } => save(ctx, conversation, from, draft).await,
    };
    answered.unwrap_or_else(|refused| refused)
}

type Answer = Result<IpcResponse, IpcResponse>;

fn storage(e: &impl std::fmt::Display) -> IpcResponse {
    IpcResponse::error(500, format!("drafts: {e}"))
}

async fn list(ctx: &DaemonContext) -> Answer {
    let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
    let drafts = db
        .call(move |conn| drafts::conversations(conn, &owner))
        .await
        .map_err(|e| storage(&e))?;
    Ok(IpcResponse::ok(&drafts))
}

async fn get(ctx: &DaemonContext, conversation: ConversationRef) -> Answer {
    let conversation = ctx.resolve_conversation(conversation)?;
    let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
    let draft = db
        .call(move |conn| drafts::load(conn, &owner, &conversation))
        .await
        .map_err(|e| storage(&e))?;
    Ok(IpcResponse::ok(&draft))
}

async fn save(
    ctx: &DaemonContext,
    conversation: ConversationRef,
    from: u64,
    draft: Draft,
) -> Answer {
    let conversation = ctx.resolve_conversation(conversation)?;
    let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
    let (named, now) = (conversation.clone(), ctx.clock.now_ms());
    let saved = db
        .call(move |conn| drafts::save(conn, &owner, &named, from, &draft, now))
        .await
        .map_err(|e| storage(&e))?;
    match &saved {
        // At the revision it was made from, it said what was stored already.
        DraftSaved::At(revision) if *revision != from => {
            ctx.publish_event(SubscriptionEvent::Workspace(WorkspaceEvent::DraftChanged {
                conversation,
                revision: *revision,
            }));
        }
        DraftSaved::At(_) | DraftSaved::Stale(_) => {}
    }
    Ok(IpcResponse::ok(&saved))
}
