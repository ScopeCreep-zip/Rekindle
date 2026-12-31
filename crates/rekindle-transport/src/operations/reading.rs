//! Reading a conversation of any kind: what was seen is stored, what is left
//! unread is published, and a direct conversation starts the timers of what
//! was shown and tells its peer, when our receipts setting is on.

use rekindle_db::repo::{read_positions, time_floors};
use rekindle_types::cross_device_sync::ReadStateEntry;
use rekindle_types::hybrid_time::TimeScope;
use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::{
    ConversationContext, ConversationRef, SubscriptionEvent, UnreadContext, UnreadIn,
};

use super::dm::{disappearing, receipts};
use super::friend::{state, FriendError, FriendHost};

/// The user saw `seen` of `conversation`.
///
/// # Errors
/// What was seen could not be stored; nothing was.
pub async fn mark_read(
    host: &dyn FriendHost,
    conversation: &ConversationRef,
    seen: &Seen,
) -> Result<(), FriendError> {
    let owner = state::owner(host)?;
    let (read, shown) = (conversation.clone(), seen.clone());
    state::db_call!(host, "store what was read", move |conn| {
        read_positions::mark_read(conn, &owner, &read, &shown)
    })
    .await?;
    publish_unread(host, conversation).await;
    if let Some(direct) = direct(conversation) {
        disappearing::displayed(host, &direct, seen).await;
    }
    if let ConversationRef::Dm { peer_key } = conversation {
        receipts::read(host, peer_key).await?;
    }
    Ok(())
}

/// Mark `conversation` unread from the message `from` on, in an epoch the time
/// authority begins now, so it stands on every device.
///
/// # Errors
/// `NotFound` when `from` is not held here, or it could not be stored.
pub async fn mark_unread(
    host: &dyn FriendHost,
    conversation: &ConversationRef,
    from: &MessageRef,
) -> Result<(), FriendError> {
    let owner = state::owner(host)?;
    let scope = TimeScope::from(conversation);
    let (epoch, time) = host.begin_epoch(&scope);
    let (unread, from) = (conversation.clone(), from.clone());
    let marked = state::db_call!(host, "store what is unread", move |conn| {
        let tx = conn.unchecked_transaction()?;
        time_floors::begin_epoch(&tx, &owner, &scope, time, epoch)?;
        let marked = read_positions::mark_unread(&tx, &owner, &unread, &from, epoch)?;
        tx.commit()?;
        Ok(marked)
    })
    .await?;
    if !marked {
        return Err(FriendError::NotFound("the message is not held here".into()));
    }
    publish_unread(host, conversation).await;
    Ok(())
}

/// Take in what another of our devices has read, and publish what that leaves
/// unread here. A conversation not held here says nothing. Its timers and
/// receipts are the other device's, where the messages were shown.
///
/// # Errors
/// It could not be stored; nothing was.
pub async fn join(host: &dyn FriendHost, read: Vec<ReadStateEntry>) -> Result<(), FriendError> {
    let owner = state::owner(host)?;
    let changed = state::db_call!(host, "store what another device read", move |conn| {
        let tx = conn.unchecked_transaction()?;
        let mut changed = Vec::new();
        for ReadStateEntry {
            conversation,
            position,
        } in read
        {
            if read_positions::join(&tx, &owner, &conversation, &position)? {
                changed.push(conversation);
            }
        }
        tx.commit()?;
        Ok(changed)
    })
    .await?;
    for conversation in &changed {
        publish_unread(host, conversation).await;
    }
    Ok(())
}

/// What is unread now, in every conversation that has something unread.
///
/// # Errors
/// It could not be counted.
pub async fn unread(host: &dyn FriendHost) -> Result<Vec<UnreadIn>, FriendError> {
    let owner = state::owner(host)?;
    let waiting = state::db_call!(host, "count what is unread", move |conn| {
        read_positions::waiting(conn, &owner)
    })
    .await?;
    Ok(waiting
        .into_iter()
        .map(|(conversation, unread)| UnreadIn {
            context: UnreadContext::Conversation(conversation),
            unread,
        })
        .collect())
}

/// What is unread in `conversation` may have changed: publish it, which the
/// frontends render as is.
pub async fn publish_unread(host: &dyn FriendHost, conversation: &ConversationRef) {
    let Ok(owner) = state::owner(host) else {
        return;
    };
    let counted = conversation.clone();
    let unread = state::db_call!(host, "count the unread messages", move |conn| {
        read_positions::unread(conn, &owner, &counted)
    })
    .await;
    match unread {
        Ok(unread) => host.publish(SubscriptionEvent::UnreadChanged(UnreadIn {
            context: UnreadContext::Conversation(conversation.clone()),
            unread,
        })),
        // Without the conversation: its key never goes into a log.
        Err(e) => tracing::warn!(error = %e, "unread count not published"),
    }
}

/// `conversation` when it is not a community's.
fn direct(conversation: &ConversationRef) -> Option<ConversationContext> {
    match conversation {
        ConversationRef::Channel { .. } | ConversationRef::Thread { .. } => None,
        ConversationRef::Dm { peer_key } => Some(ConversationContext::Dm {
            peer_key: peer_key.clone(),
        }),
        ConversationRef::GroupDm { group_id } => Some(ConversationContext::GroupDm {
            group_id: group_id.clone(),
        }),
    }
}
