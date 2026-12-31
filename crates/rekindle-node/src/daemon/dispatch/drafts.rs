//! Unsent text: one draft for each conversation, stored by the Host and shared
//! by every terminal and window.

use rekindle_db::repo::drafts;
use rekindle_ipc::protocol::drafts::{Get, List, Save};
use rekindle_ipc::protocol::{Answer, DraftRequest, Handle, IpcResponse, Refusal};
use rekindle_types::draft::DraftSaved;
use rekindle_types::subscription_events::{SubscriptionEvent, WorkspaceEvent};

use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;

/// Route one request about drafts: the router's one arm for the domain. A
/// draft is stored here only, so it needs no network.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: DraftRequest,
) -> IpcResponse {
    match state.queryable() {
        Ok(()) => request.route(&Drafts { ctx }).await,
        Err(refused) => refused.into(),
    }
}

/// What answers every request about drafts.
struct Drafts<'a> {
    ctx: &'a DaemonContext,
}

fn storage(e: &impl std::fmt::Display) -> Refusal {
    Refusal::new(500, format!("drafts: {e}"))
}

impl Handle<List> for Drafts<'_> {
    async fn handle(&self, _: List) -> Answer<List> {
        let (db, owner) = self.ctx.require_identity()?;
        db.call(move |conn| drafts::conversations(conn, &owner))
            .await
            .map_err(|e| storage(&e))
    }
}

impl Handle<Get> for Drafts<'_> {
    async fn handle(&self, request: Get) -> Answer<Get> {
        let conversation = self.ctx.resolve_conversation(request.conversation)?;
        let (db, owner) = self.ctx.require_identity()?;
        db.call(move |conn| drafts::load(conn, &owner, &conversation))
            .await
            .map_err(|e| storage(&e))
    }
}

impl Handle<Save> for Drafts<'_> {
    async fn handle(&self, request: Save) -> Answer<Save> {
        let Save { from, draft, .. } = request;
        let conversation = self.ctx.resolve_conversation(request.conversation)?;
        let (db, owner) = self.ctx.require_identity()?;
        let (named, now) = (conversation.clone(), self.ctx.clock.now_ms());
        let saved = db
            .call(move |conn| drafts::save(conn, &owner, &named, from, &draft, now))
            .await
            .map_err(|e| storage(&e))?;
        match &saved {
            // At the revision it was made from, it said what was stored
            // already.
            DraftSaved::At(revision) if *revision != from => {
                self.ctx.publish_event(SubscriptionEvent::Workspace(
                    WorkspaceEvent::DraftChanged {
                        conversation,
                        revision: *revision,
                    },
                ));
            }
            DraftSaved::At(_) | DraftSaved::Stale(_) => {}
        }
        Ok(saved)
    }
}
