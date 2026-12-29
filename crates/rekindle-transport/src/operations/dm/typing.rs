//! Our typing indicator in a DM or a group DM, decided in the backend (plan
//! E2.3).
//!
//! A window only reports its draft (the `dm::Typing` request, a group's
//! `Typing`): `typing` is whether it holds text. The session state is
//! `rekindle_events::typing::TypingSessions` on the Host's
//! [`FriendStores`](crate::operations::friend::FriendStores): the first
//! input sends the start and arms the idle timer, input every
//! `TYPING_REFRESH_MS` sends it again (the receiver lapses an unrefreshed
//! start, `operations::typing`), and the stop goes out once the draft is
//! cleared or `TYPING_IDLE_MS` passes without input. Sending the message
//! ends the session without a stop frame: the receiver clears the
//! indicator when the message arrives.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DirectBody, Typing};
use rekindle_events::typing::{Input, Lapse};
use rekindle_types::subscription_events::{ConversationContext, ConversationRef};

use super::frame;
use super::send::send_to_peer;
use crate::operations::friend::{state, verification, FriendError, FriendHost};

/// Send our typing state in `conversation`: to a friend as a pairwise frame,
/// to a group sealed like content and as a hint only. Dropped, never queued,
/// when there is no route.
async fn send(
    host: &dyn FriendHost,
    conversation: &ConversationContext,
    typing: bool,
) -> Result<(), FriendError> {
    let body = DirectBody::Typing(Typing { typing });
    match conversation {
        ConversationContext::Dm { peer_key } => {
            if !may_type(host, peer_key).await? {
                return Ok(());
            }
            send_to_peer(host, peer_key, &body).await
        }
        ConversationContext::GroupDm { group_id } => {
            crate::operations::group_dm::content::hint_only(host, group_id, &body).await
        }
    }
}

/// Whether our typing state may go to `to`: something decrypted under our
/// session with them (typing never opens one), and no unacknowledged change
/// of their verified key (plan audit R-4).
async fn may_type(host: &dyn FriendHost, to: &str) -> Result<bool, FriendError> {
    if verification::key_change(host, to).await?.is_some() {
        return Ok(false);
    }
    frame::answered(host, to).await
}

/// The window's draft in `conversation` changed: `typing` is whether it holds
/// text.
///
/// # Errors
/// The peer is not a public key, the group is not one we hold, or the start
/// or stop could not be sent.
pub async fn report_draft(
    host: &dyn FriendHost,
    conversation: &ConversationContext,
    typing: bool,
) -> Result<(), FriendError> {
    if let ConversationContext::Dm { peer_key } = conversation {
        state::require_public_key(peer_key)?;
    }
    let ctx = ConversationRef::from(conversation);
    if !typing {
        let ended = host.stores().typing_out.lock().end(&ctx);
        return if ended {
            send(host, conversation, false).await
        } else {
            Ok(())
        };
    }
    let now = host.clock().now_ms();
    let input = host.stores().typing_out.lock().input(ctx, now);
    match input {
        Input::Started => {
            watch_idle(host, conversation);
            send(host, conversation, true).await
        }
        Input::Refresh => send(host, conversation, true).await,
        Input::Quiet => Ok(()),
    }
}

/// Our message in `conversation` went out: it ends the typing session.
pub(super) fn message_sent(host: &dyn FriendHost, conversation: &ConversationContext) {
    host.stores()
        .typing_out
        .lock()
        .end(&ConversationRef::from(conversation));
}

/// Send the stop once the session in `conversation` goes idle; input moves
/// the deadline, and an ended session or a lock ends the watch.
fn watch_idle(host: &dyn FriendHost, conversation: &ConversationContext) {
    let (owned, conversation) = (host.owned(), conversation.clone());
    host.scope().spawn_or_drop("typing idle stop", async move {
        let ctx = ConversationRef::from(&conversation);
        loop {
            let now = owned.clock().now_ms();
            let lapse = owned.stores().typing_out.lock().idle(&ctx, now);
            match lapse {
                Lapse::Pending(deadline) => {
                    tokio::time::sleep(Duration::from_millis(deadline.saturating_sub(now))).await;
                }
                Lapse::Ended => {
                    if let Err(e) = send(owned.as_ref(), &conversation, false).await {
                        tracing::debug!(error = %e, "typing stop not sent");
                    }
                    return;
                }
                Lapse::Gone => return,
            }
        }
    });
}
