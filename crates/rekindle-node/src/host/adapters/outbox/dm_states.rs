//! The outbox's state changes as the unlocked identity sees them: a `dm`,
//! `group_dm` or friend-request row's send status published, a settled
//! `Unfriended` row ending its removal, and a settled handshake row ending
//! a former group member's sessions once nothing shared remains.

use rekindle_outbox::{StateChange, StreamKind};
use rekindle_transport::operations::dm::handshake;
use rekindle_transport::operations::friend::{self, FriendHost};
use rekindle_types::subscription_events::{ChannelMessageEvent, GroupDmEvent, SubscriptionEvent};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::host::adapters::friends::HostFriends;

/// Every state change of a `dm` row, as the one send-state event; a
/// settled `Unfriended` row forgets the removed friend. A removal whose
/// row settled before a restart ends at the first pass.
pub(super) async fn publish_states(
    friends: HostFriends,
    mut changes: broadcast::Receiver<StateChange>,
    stop: CancellationToken,
) {
    forget_removed(&friends).await;
    friends.sweep_participant_writers().await;
    rekindle_transport::operations::group_dm::sweep_former_member_sessions(&friends).await;
    rekindle_transport::operations::group_dm::sweep_own_ended(&friends).await;
    loop {
        // Biased, stop first: a lock beside a queued change publishes
        // nothing more (the rows hold the states).
        let change = tokio::select! {
            biased;
            () = stop.cancelled() => return,
            change = changes.recv() => change,
        };
        match change {
            Ok(change) => {
                if let Some(event) = send_status(&change) {
                    friends.publish(event);
                }
                if ends_removal(&change) {
                    forget_removed(&friends).await;
                }
                if let Some(peer) = settled_handshake_peer(&change) {
                    rekindle_transport::operations::group_dm::end_former_member_sessions(
                        &friends, peer,
                    )
                    .await;
                }
            }
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                tracing::warn!(missed, "outbox state changes missed; the rows hold them");
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

/// Whether `change` settles an `Unfriended` row (acknowledged, or failed
/// at its deadline): the removal it carried ends.
fn ends_removal(change: &StateChange) -> bool {
    change.kind == StreamKind::FriendHandshake
        && handshake::unfriended_peer(&change.client_id).is_some()
        && !rekindle_outbox::state::is_unsettled(change.state)
}

/// The peer of a handshake row `change` settles: the last queued row to a
/// former group member may leave nothing that needs a session.
fn settled_handshake_peer(change: &StateChange) -> Option<&str> {
    if change.kind != StreamKind::FriendHandshake
        || rekindle_outbox::state::is_unsettled(change.state)
    {
        return None;
    }
    change.stream.strip_prefix("friend_handshake:")
}

async fn forget_removed(friends: &HostFriends) {
    if let Err(e) = friend::forget_removed(friends).await {
        tracing::warn!(error = %e, "forgetting removed friends failed");
    }
}

/// The `GroupDmEvent::SendStatus` of a `group_dm` row's change, the
/// `DmSendStatus` of a `dm` row's change, or of our friend request's
/// (its `FriendRequest:` client id names it on the peer's pending row).
fn send_status(change: &StateChange) -> Option<SubscriptionEvent> {
    if change.kind == StreamKind::GroupDm {
        return Some(SubscriptionEvent::GroupDm(GroupDmEvent::SendStatus {
            group_id: change.stream.strip_prefix("group_dm:")?.to_owned(),
            client_id: change.client_id.clone(),
            state: change.state,
            retry: change.retry,
        }));
    }
    let peer = match change.kind {
        // A control row (`StreamRecord`) has no message to show a state on.
        StreamKind::Dm if change.client_id.starts_with("StreamRecord:") => return None,
        StreamKind::Dm => change.stream.strip_prefix("dm:")?,
        StreamKind::FriendHandshake if change.client_id.starts_with("FriendRequest:") => {
            change.stream.strip_prefix("friend_handshake:")?
        }
        _ => return None,
    };
    Some(SubscriptionEvent::ChannelMessage(
        ChannelMessageEvent::DmSendStatus {
            conversation_id: peer.to_owned(),
            client_id: change.client_id.clone(),
            state: change.state,
            retry: change.retry,
        },
    ))
}

#[cfg(test)]
#[path = "dm_tests.rs"]
mod tests;
