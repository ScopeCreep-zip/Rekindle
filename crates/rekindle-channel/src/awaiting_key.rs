//! A post composed before we hold its channel's key (plan E3.2 S7l,
//! finding F9-1, decided from research 2026-11-17): it is **queued, not
//! refused**. Its outbox `channel_post` row waits in state `awaiting_key`,
//! keyed by its client id, its plaintext in its `messages` row (SQLCipher),
//! until the key is installed; then it is released (`queued`) in
//! composition order per channel, and its stream's sender seals and appends
//! it like any post ([`crate::outbox_send`], plan E3.3): sealed then under
//! the newest generation held (never at queue time, so a rotation while it
//! waited cannot leave it under an old key) and signed with the time it was
//! composed at, which is its place in the channel. A later post of the
//! channel queues behind a waiting one; a post released or retried while
//! the key is absent again is deferred by the sender until it is held. Past [`KEY_WAIT_MS`] from composition it
//! fails with "the community key did not arrive" (Retry or Delete); our
//! departure discards it; a lock keeps it.
//!
//! Signal-Desktop keeps a send as a durable job for `MAX_RETRY_TIME =
//! durations.DAY` (`ts/jobs/conversationJobQueue.preload.ts`);
//! matrix-rust-sdk's send queue keeps a local echo `NotSentYet` and runs
//! key sharing as a step of the send; none refuses a send for a missing
//! group key, none falls back to plaintext.

use std::collections::HashSet;

use rekindle_types::message::SendState;

use crate::deps::ChannelMessagingDeps;
use crate::error::ChannelError;

/// How long a post waits for its channel's key from composition: one day
/// (Signal-Desktop's `MAX_RETRY_TIME = durations.DAY`, plan F9-1).
pub const KEY_WAIT_MS: i64 = 24 * 60 * 60 * 1000;

/// Whether a post to `channel_id` must wait: we hold no key to seal it, or
/// an earlier post of the channel still waits (first-composed first).
///
/// # Errors
/// `channel_id` is not a channel id.
pub async fn must_wait<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
) -> Result<bool, ChannelError> {
    if !crate::text_keys::holds_text_key(deps, community_id, channel_id)? {
        return Ok(true);
    }
    Ok(deps
        .waiting_posts(community_id)
        .await
        .iter()
        .any(|post| post.channel == channel_id))
}

/// Release what waits in `community_id` when the key of `channel_id` is
/// already here: a post that waited only behind an earlier one.
///
/// # Errors
/// `channel_id` is not a channel id.
pub async fn release_if_keyed<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
) -> Result<(), ChannelError> {
    if crate::text_keys::holds_text_key(deps, community_id, channel_id)? {
        release_waiting_posts(deps, community_id).await;
    }
    Ok(())
}

/// A key of `community_id` was installed: release its waiting posts whose
/// channel's key we now hold to their stream (`queued`), each channel's in
/// composition order. A channel still without its key, or whose
/// head another release took, is left to that key's release.
pub async fn release_waiting_posts<D: ChannelMessagingDeps>(deps: &D, community_id: &str) {
    let mut held_back: HashSet<String> = HashSet::new();
    for post in deps.waiting_posts(community_id).await {
        if held_back.contains(&post.channel) {
            continue;
        }
        let keyed =
            crate::text_keys::holds_text_key(deps, community_id, &post.channel).unwrap_or(false);
        if !keyed || !deps.release_waiting_post(&post.message).await {
            held_back.insert(post.channel.clone());
            continue;
        }
        tracing::info!(message = %post.message, "channel post released: the community key came");
        deps.emit_send_state(
            &post.community,
            &post.channel,
            &post.message,
            SendState::Queued,
        );
    }
}
