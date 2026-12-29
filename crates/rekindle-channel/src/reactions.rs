//! Channel reactions (plan E3.3, rules R1–R4): a reaction is an op on its
//! reactor's channel outbox, aggregated by readers
//! ([`crate::history::build_reaction_groups`]), with the gossip envelope
//! as the fast path.

use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload};

use rekindle_types::message::{ChannelPost, PostEntry};

use crate::deps::ChannelMessagingDeps;
use crate::error::ChannelError;
use crate::history::MAX_REACTION_KEY_LEN;

/// Build the `CommunityEnvelope::Control(ReactionAdded|ReactionRemoved)`
/// for gossip broadcast. The `added` flag selects the variant.
#[must_use]
pub fn build_reaction_envelope(
    channel_id: String,
    message_id: String,
    expression: String,
    reactor_pseudonym: String,
    added: bool,
) -> CommunityEnvelope {
    let payload = if added {
        ControlPayload::ReactionAdded {
            channel_id,
            message_id,
            emoji: expression,
            reactor_pseudonym,
        }
    } else {
        ControlPayload::ReactionRemoved {
            channel_id,
            message_id,
            emoji: expression,
            reactor_pseudonym,
        }
    };
    CommunityEnvelope::control(payload)
}

/// Add or remove our reaction `expression` on `message_id` (rules R1–R4):
/// an op on our channel outbox (`M`/4), queued on the channel's
/// `channel_post` stream and drained with our other entries; readers
/// aggregate it from our outbox. The `ReactionAdded`/`ReactionRemoved`
/// gossip is the fast path for online peers.
///
/// # Errors
/// The channel is unknown, the key is empty or over
/// [`MAX_REACTION_KEY_LEN`], we hold no pseudonym, or the queue failed.
pub async fn persist_reaction<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
    message_id: &str,
    expression: &str,
    added: bool,
) -> Result<(), ChannelError> {
    if expression.is_empty() || expression.len() > MAX_REACTION_KEY_LEN {
        return Err(ChannelError::Adapter(format!(
            "a reaction key is 1 to {MAX_REACTION_KEY_LEN} bytes"
        )));
    }
    deps.channel_info(community_id, channel_id)
        .ok_or_else(|| ChannelError::ChannelNotFound(channel_id.into()))?;
    let reactor_pseudonym = deps
        .my_pseudonym_hex(community_id)
        .ok_or_else(|| ChannelError::PseudonymKeyMissing(community_id.to_string()))?;
    let post = ChannelPost {
        governance_cut: Vec::new(),
        community: community_id.to_owned(),
        channel: channel_id.to_owned(),
        message: crate::pipeline::random_message_id("reaction:"),
        time: deps.stamp(community_id),
        entry: PostEntry::Reaction {
            target: message_id.to_owned(),
            emoji: expression.to_owned(),
            added,
        },
    };
    deps.commit_entry(post).await?;
    let envelope = build_reaction_envelope(
        channel_id.to_string(),
        message_id.to_string(),
        expression.to_string(),
        reactor_pseudonym,
        added,
    );
    if let Err(error) = deps.send_to_mesh(community_id, &envelope) {
        tracing::debug!(community_id, %error, "reaction gossip not sent; readers take it from our outbox");
    }
    Ok(())
}

#[cfg(test)]
#[path = "reactions_tests.rs"]
mod tests;
