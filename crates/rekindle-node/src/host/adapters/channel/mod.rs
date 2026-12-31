//! The Host's channel messaging adapter (plan E3.1 E2b): one implementation
//! of `rekindle_channel::ChannelMessagingDeps` over the [`DaemonContext`] —
//! its community store, database, record pool, outbox and governance
//! adapter — on both modes. It replaces the daemon's own send (its
//! `dispatch/channel_message.rs` send over the transport's
//! `operations/channel.rs`), and the desktop's former channel adapter.
//!
//! File split: this module holds the struct, the send entry and the
//! settle task; `deps_impl` is the single trait impl and delegates;
//! `state` the community-store reads and mutations; `dht` the record
//! writes and reads; `persist` the stored rows and the outbox; `ingest`
//! the received posts; `blocks` the community blocks its gate reads; `events` the echo and delivery state on the Host bus; `history` the reads.

use std::sync::Arc;

use rekindle_channel::error::ChannelError;
use rekindle_channel::ChannelSendResult;
use rekindle_ipc::protocol::Refusal;
use rekindle_lifecycle::{ScopeClosed, SessionScope};
use rekindle_records::port::RecordPort;
use rekindle_types::draft::SentDraft;
use rekindle_types::subscription_events::ConversationRef;

use crate::daemon::dispatch::DaemonContext;
use crate::host::adapters::governance::HostGovernance;

mod admission;

mod blocks;
pub(crate) mod changes;
mod departed_posts;
pub mod deps_impl;
mod events;
pub(crate) mod held_changes;
pub(crate) mod history;
pub mod ingest;
mod mod_report;
pub(crate) mod not_delivered;
mod outbox_entries;
mod outbox_gap;
mod outbox_hold;
mod outbox_read;
mod outbox_unmapped;
pub(crate) use outbox_read::outbox_stream;
mod forum_post;
pub(crate) mod outbox_send;
mod persist;
mod received;
pub(crate) mod rich;
pub mod stage_sound;
mod state;
mod thread_receive;
mod thread_refusal;

/// The Host, as the channel pipeline sees it.
#[derive(Clone)]
pub struct HostChannel {
    gov: HostGovernance,
    #[cfg(all(feature = "webdriver-test", debug_assertions))]
    skip_local_post_permission: bool,
}

impl crate::host::Host {
    /// The channel adapter over this Host.
    #[must_use]
    pub fn channel(&self) -> HostChannel {
        HostChannel::new(&self.ctx)
    }
}

impl HostChannel {
    /// The channel adapter over `gov`'s Host.
    pub(crate) fn of_governance(gov: &HostGovernance) -> Self {
        Self {
            gov: gov.clone(),
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            skip_local_post_permission: false,
        }
    }

    /// The channel adapter over `ctx`.
    pub(crate) fn new(ctx: &DaemonContext) -> Self {
        Self {
            gov: crate::daemon::dispatch::adapter(ctx),
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            skip_local_post_permission: false,
        }
    }

    #[cfg(all(feature = "webdriver-test", debug_assertions))]
    pub(crate) fn for_post_skipping_local_permission(ctx: &DaemonContext) -> Self {
        Self {
            skip_local_post_permission: true,
            ..Self::new(ctx)
        }
    }

    /// The Host's chunk caches, for the expression store.
    fn files(&self) -> crate::host::adapters::files::HostFiles {
        crate::host::adapters::files::HostFiles::new(self.gov.clone())
    }

    fn ctx(&self) -> &DaemonContext {
        self.gov.context()
    }

    /// The record pool of the running transport.
    fn records(&self) -> Result<Arc<dyn RecordPort>, ChannelError> {
        let transport = (self.ctx().transport.read().clone())
            .ok_or_else(|| ChannelError::Adapter("transport not started".into()))?;
        transport
            .require_records()
            .map_err(|e| ChannelError::Adapter(format!("record pool: {e}")))
    }

    /// The unlocked identity's key and database.
    fn owner_and_db(&self) -> Result<(String, rekindle_db::Db), ChannelError> {
        let owner = (self.ctx().session.read().as_ref())
            .map(|s| s.identity.public_key_hex.clone())
            .ok_or_else(|| ChannelError::Adapter("no identity unlocked".into()))?;
        let db = (self.ctx().db.current()).map_err(|e| ChannelError::Adapter(e.to_string()))?;
        Ok((owner, db))
    }

    /// Send `body` to `channel_id` of `community_id`, as a reply to the
    /// message `reply_to` when given, typed as the channel's draft at revision
    /// `draft` when given.
    ///
    /// # Errors
    /// The pipeline's refusal or failure.
    pub(crate) async fn send(
        &self,
        community_id: &str,
        channel_id: &str,
        body: &str,
        reply_to: Option<String>,
        draft: Option<u64>,
    ) -> Result<ChannelSendResult, ChannelError> {
        self.refuse_removed(community_id)?;
        let conversation = ConversationRef::channel(community_id, channel_id);
        let draft = SentDraft::at(draft, conversation, body, reply_to.as_deref());
        let sent = rekindle_channel::send_channel_message(
            self,
            community_id,
            channel_id,
            body,
            reply_to,
            draft,
        )
        .await?;
        self.gov.end_channel_typing(community_id, channel_id);
        Ok(sent)
    }

    /// Refuse a write to a community we were removed from: it is read-only
    /// history (plan E3.2 S9 own removal). Reads stay allowed.
    ///
    /// # Errors
    /// `PermissionDenied` once the merge found our removal.
    pub(crate) fn refuse_removed(&self, community_id: &str) -> Result<(), ChannelError> {
        match self.ctx().communities.own_removal(community_id) {
            Some(removal) => Err(ChannelError::Removed {
                banned: removal.banned,
            }),
            None => Ok(()),
        }
    }

    /// Forward our stored copy of a message into another channel (plan
    /// E3.1 E2d): the pipeline seals its body under the destination's key,
    /// stores our row, writes our slot as a `ChannelForward` and gossips it.
    ///
    /// # Errors
    /// The pipeline's refusal or failure (the source is not stored here).
    pub(crate) async fn forward(
        &self,
        params: rekindle_channel::ForwardChannelMessageParams<'_>,
    ) -> Result<ChannelSendResult, ChannelError> {
        self.refuse_removed(params.dest_community)?;
        rekindle_channel::forward_channel_message(self, params).await
    }
}

/// `error`, which stopped `what`, as the request's refusal.
pub(crate) fn refusal(error: &ChannelError, what: &str) -> Refusal {
    let message = format!("{what}: {error}");
    let code = match error {
        ChannelError::Removed { .. } => {
            return Refusal::with_remediation(403, message, REMOVED_REMEDIATION)
        }
        ChannelError::PermissionDenied(_) => 403,
        ChannelError::ChannelNotFound(_) | ChannelError::CommunityNotFound(_) => 404,
        ChannelError::InvalidId(_)
        | ChannelError::InvalidForumPost(_)
        | ChannelError::ForumChannel => 400,
        ChannelError::ChangeRefused(_) => 409,
        ChannelError::BodyTooLarge { .. } | ChannelError::EntryTooLarge { .. } => 413,
        ChannelError::SlowmodeActive { .. } => 429,
        ChannelError::StaleDraft => rekindle_types::draft::STALE,
        ChannelError::IdentitySecretUnavailable
        | ChannelError::PseudonymKeyMissing(_)
        | ChannelError::MekMissing { .. }
        | ChannelError::Encrypt(_)
        | ChannelError::Decrypt(_)
        | ChannelError::Encoding(_)
        | ChannelError::Storage(_)
        | ChannelError::Adapter(_) => 500,
    };
    Refusal::new(code, message)
}

/// What a member removed from a community can do (plan E3.2 S9 R3-4,
/// Element's "You were removed … Forget this room"): not unlock, which the
/// CLI suggests for a bare 403.
pub(crate) const REMOVED_REMEDIATION: &str =
    "you can rejoin with a new invite, or forget the community (rekindle community forget)";

/// What a post that waited past its deadline for its channel's key shows
/// (plan E3.2 S7l, F9-1); Retry and Delete stay on it.
pub(crate) fn key_did_not_arrive_text() -> String {
    format!("Not sent: {}", rekindle_outbox::KEY_DID_NOT_ARRIVE)
}

/// Publish thread delivery status and tell the windows of each post that
/// waited past its deadline for its
/// channel's key (the outbox engine fails it with
/// [`rekindle_outbox::KEY_DID_NOT_ARRIVE`]), with the reason they show.
/// Runs on the unlock scope.
///
/// # Errors
/// [`ScopeClosed`] when the unlock already ended.
pub(crate) fn start_key_deadline(
    ctx: &DaemonContext,
    scope: &Arc<SessionScope>,
) -> Result<(), ScopeClosed> {
    let Some(posts) = ctx.outbox.channel_posts() else {
        return Ok(());
    };
    let channel = HostChannel::new(ctx);
    let mut changes = posts.changes();
    scope.spawn_with_token("channel post status", |stop| async move {
        loop {
            let change = match stop.run_until_cancelled(changes.recv()).await {
                None | Some(Err(tokio::sync::broadcast::error::RecvError::Closed)) => return,
                Some(Err(tokio::sync::broadcast::error::RecvError::Lagged(missed))) => {
                    tracing::warn!(missed, "channel post states missed; the rows hold them");
                    continue;
                }
                Some(Ok(change)) => change,
            };
            if channel.thread_send_status(&change) {
                continue;
            }
            let expired = change.kind == rekindle_outbox::StreamKind::ChannelPost
                && change.state == rekindle_types::message::SendState::Failed
                && change.wedge_reason.as_deref() == Some(rekindle_outbox::KEY_DID_NOT_ARRIVE);
            if !expired {
                continue;
            }
            match posts.post(&change.client_id).await {
                Ok(Some(post)) => {
                    // Stored with the row, so a reload still says why.
                    channel
                        .store_failure_reason(&post.message, &key_did_not_arrive_text())
                        .await;
                    channel.send_state_impl(
                        &post.community,
                        &post.channel,
                        &post.message,
                        rekindle_types::message::SendState::Failed,
                        Some(key_did_not_arrive_text()),
                    );
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "expired channel post not read"),
            }
        }
    })
}

/// A key of `community_id` was installed (plan E3.2 S7l, F9-1): its posts
/// waiting for it are released to their writes, on the unlock scope. The
/// install is the trigger; nothing polls.
pub(crate) fn release_waiting_posts(gov: &HostGovernance, community_id: &str) {
    if gov.context().outbox.channel_posts().is_none() {
        return;
    }
    let channel = HostChannel::of_governance(gov);
    let community = community_id.to_owned();
    let releases = gov.context().outbox.channel_release_lock();
    rekindle_governance_runtime::deps::GovernanceRuntimeDeps::scope(gov).spawn_or_drop(
        "channel posts released",
        async move {
            // One release at a time: two would race to claim a channel's
            // posts and could finish their writes out of order.
            let _one_at_a_time = releases.lock().await;
            rekindle_channel::awaiting_key::release_waiting_posts(&channel, &community).await;
        },
    );
}
