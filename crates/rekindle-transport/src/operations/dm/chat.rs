//! Messages in DMs and group DMs: committing ours, storing theirs, history;
//! and the inbox.

use rekindle_codec::capnp_codec::direct::{ClientId, DirectBody, DmText};
use rekindle_types::draft::SentDraft;
use rekindle_types::dto::dm::{DmInboxEntry, DmMessage};
use rekindle_types::epoch::StreamPlace;
use rekindle_types::friend::FriendshipState;
use rekindle_types::history_place::{HistoryCursor, HistoryPage, HistoryPlace};
use rekindle_types::hybrid_time::{HybridTime, ReceivedTime, TimeScope};
use rekindle_types::message::{ConversationType, SendState};
use rekindle_types::subscription_events::{
    ChannelMessageEvent, ConversationContext, SubscriptionEvent,
};

use super::outbox::OutgoingDm;
use crate::operations::friend::{state, FriendError, FriendHost};

/// A fresh client id: a UUID v7 from the Host's clock and generator
/// (C9.2), so ids sort by send time.
pub(crate) fn mint_client_id(host: &dyn FriendHost) -> ClientId {
    let mut random = [0u8; 10];
    host.rng().fill(&mut random);
    *uuid::Builder::from_unix_timestamp_millis(host.clock().now_ms(), &random)
        .into_uuid()
        .as_bytes()
}

/// A client id as the `messages.message_id` column stores it.
#[must_use]
pub fn client_id_text(id: &ClientId) -> String {
    uuid::Uuid::from_bytes(*id).to_string()
}

/// The client id in `text` (a UUID), as a reply names its parent.
///
/// # Errors
/// `Invalid` when `text` is not a UUID.
pub fn parse_client_id(text: &str) -> Result<ClientId, FriendError> {
    uuid::Uuid::parse_str(text)
        .map(|id| *id.as_bytes())
        .map_err(|e| FriendError::Invalid(format!("message id {text}: {e}")))
}

/// A verified message of someone else's, to store in the conversation it was
/// received in.
pub(crate) struct ReceivedText {
    pub conversation: ConversationContext,
    pub sender: String,
    pub text: DmText,
    /// When its writer says they wrote it.
    pub written: HybridTime,
    /// The entry's place in the sender's stream (plan E2.5).
    pub stream_place: Option<StreamPlace>,
    /// The `unprocessed` row it came as, tagged with its client id in the
    /// same transaction (plan E7.1), so its expiry deletes a row a crash
    /// left behind.
    pub unprocessed: Option<rekindle_db::repo::unprocessed::UnprocessedKey>,
}

impl ReceivedText {
    /// Store it unread, where the node's time authority places it and fitted
    /// into its sender's stream (`rekindle_db::repo::received_dm`); the place
    /// it stands at, or `None` when it was already held (a replay, or the
    /// other copy of it). Its timer starts at its first display.
    ///
    /// # Errors
    /// The identity is locked, or the write failed.
    pub(crate) async fn store(
        self,
        host: &dyn FriendHost,
    ) -> Result<Option<HistoryPlace>, FriendError> {
        let owner = state::owner(host)?;
        let owner_key = host.local_party()?.owner();
        let time = host.place(
            &TimeScope::from(&self.conversation),
            ReceivedTime::of_verified(self.written),
        );
        state::db_call!(host, "store received message", move |conn| {
            let tx = conn.unchecked_transaction()?;
            let message_id = client_id_text(&self.text.client_id);
            let reply_to = self.text.reply_to.as_ref().map(client_id_text);
            let dm = rekindle_db::repo::messages::NewDm {
                owner_key: &owner,
                peer_key: self.conversation.id(),
                conversation_type: self.conversation.kind(),
                expire_seconds: self.text.expire_seconds,
                expire_at: None,
                sender_key: &self.sender,
                body: &self.text.body,
                time,
                message_id: &message_id,
                reply_to: reply_to.as_deref(),
                send_state: SendState::Delivered,
                stream_place: self.stream_place,
            };
            let (stored, at) = rekindle_db::repo::received_dm::insert_received(&tx, &dm)?;
            if let Some(key) = self.unprocessed {
                rekindle_db::repo::unprocessed::tag(&tx, &owner_key, &key, &message_id)?;
            }
            tx.commit()?;
            let place = HistoryPlace::of(at, &self.sender, self.stream_place, stored.id);
            Ok(stored.inserted.then_some(place))
        })
        .await
    }
}

/// A stored message as a conversation's window shows it (`owner`: ours).
fn shown(row: rekindle_db::repo::messages::DmRow, owner: &str) -> DmMessage {
    DmMessage {
        id: row.id,
        place: row.place(),
        message_id: row.message_id,
        is_own: row.sender_key == owner,
        sender_id: row.sender_key,
        body: row.body,
        timestamp: row.time.wall_ms_i64(),
        send_state: row.send_state,
        history_gap_through: row.history_gap_through,
        expire_seconds: row.expire_seconds,
        expire_at: row.expire_at,
        timer_notice_seconds: row.timer_notice_seconds,
        reply_to_id: row.reply_to,
    }
}

/// A direct message to send.
#[derive(Clone, Copy, Default)]
pub struct NewText<'a> {
    pub body: &'a str,
    /// The client id of the message it answers.
    pub reply_to: Option<&'a str>,
    /// The revision of the conversation's draft it was typed as.
    pub draft: Option<u64>,
}

/// Commit our message `text` in `conversation` to the outbox with its local
/// echo, and empty the draft it was typed as, in one transaction; then end our
/// typing there. The row as stored: it is `queued`, then takes the outbox's
/// states. The caller publishes it.
///
/// # Errors
/// The message could not be committed; the draft is as it was.
pub(crate) async fn commit(
    host: &dyn FriendHost,
    conversation: &ConversationContext,
    NewText {
        body,
        reply_to: answered,
        draft,
    }: NewText<'_>,
) -> Result<DmMessage, FriendError> {
    let reply_to = answered.map(parse_client_id).transpose()?;
    let draft = SentDraft::at(draft, conversation.into(), body, answered);
    let owner = state::owner(host)?;
    let outbox = host.outbox()?;
    let client_id = mint_client_id(host);
    let message_id = client_id_text(&client_id);
    // The timer in force now travels with the message (plan E7.1).
    let expire_seconds = super::disappearing::timer(host, conversation).await;
    let payload = super::outbox::payload(&DirectBody::DmText(DmText {
        client_id,
        body: body.to_string(),
        reply_to,
        expire_seconds,
    }))?;
    let dm = OutgoingDm {
        client_id: message_id.clone(),
        payload,
        sender: owner.clone(),
        body: body.to_string(),
        reply_to: reply_to.as_ref().map(client_id_text),
        expire_seconds,
        draft: draft.clone(),
    };
    outbox.enqueue(conversation.clone(), dm).await?;
    if let Some(draft) = draft {
        host.publish(draft.emptied());
    }
    if expire_seconds > 0 {
        super::disappearing::wake(host);
    }
    super::typing::message_sent(host, conversation);
    own_message(host, conversation.kind(), &message_id)
        .await?
        .map(|row| shown(row, &owner))
        .ok_or_else(|| FriendError::Failed(format!("message {message_id} not committed")))
}

/// Acknowledge `peer`'s verified key change: the send its review held was
/// committed (plan E2.3).
async fn acknowledge_key_change(host: &dyn FriendHost, peer: &str) -> Result<(), FriendError> {
    let (ours, theirs) = crate::operations::friend::verification::keys(host, peer)?;
    state::db_call!(host, "acknowledge the key change", move |conn| {
        rekindle_db::repo::signal_identities::acknowledging(conn, &ours, &theirs, |_| Ok(()))
    })
    .await
}

/// Refuse a message to `to` unless they are a friend or we asked them to be
/// one, whose conversation goes on (`friend::gated_port`): to anyone else it
/// could only fail once it was stored, when nothing says why.
async fn may_write(host: &dyn FriendHost, to: &str) -> Result<(), FriendError> {
    let why = match state::stored_friendship(host, to).await? {
        Some(FriendshipState::Accepted | FriendshipState::PendingOut) => return Ok(()),
        Some(FriendshipState::Removing) => "They are being removed from your friends",
        None => "You can write to them once you are friends",
    };
    Err(FriendError::Conflict(why.into()))
}

/// [`commit`] our message to `to` and return once it is committed (plan
/// E2.5, D22). The stored row is published as
/// `DirectMessageSent` (plan E6.11), so every window of the conversation
/// shows it whatever it rendered before. A send whose review was held on `to`'s
/// verified key changing acknowledges the change first
/// (`acknowledges_key_change`, plan E2.3).
///
/// # Errors
/// `Conflict` when `to` is no friend of ours, or the message could not be
/// committed.
pub async fn send_dm(
    host: &dyn FriendHost,
    to: &str,
    text: NewText<'_>,
    acknowledges_key_change: bool,
) -> Result<DmMessage, FriendError> {
    state::require_public_key(to)?;
    text.reply_to.map(parse_client_id).transpose()?;
    may_write(host, to).await?;
    if acknowledges_key_change {
        acknowledge_key_change(host, to).await?;
    }
    let message = commit(host, &with(to), text).await?;
    host.publish(SubscriptionEvent::ChannelMessage(
        ChannelMessageEvent::DirectMessageSent {
            conversation_id: to.to_string(),
            reply_to_id: message.reply_to_id.clone(),
            message: Box::new(message.clone()),
        },
    ));
    Ok(message)
}

/// Our DM with `peer`.
pub(crate) fn with(peer: &str) -> ConversationContext {
    ConversationContext::Dm {
        peer_key: peer.to_owned(),
    }
}

/// The peer of our stored message `message_id` (a client id), for the
/// resend's review; `None` when we sent none with that id.
///
/// # Errors
/// The identity is locked or the read failed.
pub async fn retry_peer(
    host: &dyn FriendHost,
    message_id: &str,
) -> Result<Option<String>, FriendError> {
    let own = own_message(host, ConversationType::Dm, message_id).await?;
    Ok(own.map(|dm| dm.peer_key))
}

async fn own_message(
    host: &dyn FriendHost,
    kind: ConversationType,
    message_id: &str,
) -> Result<Option<rekindle_db::repo::messages::DmRow>, FriendError> {
    let owner = state::owner(host)?;
    let mid = message_id.to_string();
    state::db_call!(host, "read our message", move |conn| {
        rekindle_db::repo::messages::own_message(conn, &owner, kind, &mid)
    })
    .await
}

/// The user's Retry of any outbox row by its client id (plan E2.5): a
/// direct message, a handshake row (a request, an invite's redemption) or
/// a channel post, queued again under the **same** client id, so the peer
/// keeps one copy, and no new row is stored; a channel post's write is
/// made again through the channel send path (`OutboxDeps::reissue`). A
/// direct message must have failed; a retry whose review was held on the
/// peer's verified key changing acknowledges the change (plan E2.3, R-4).
///
/// # Errors
/// `Conflict` when our direct message with that id did not fail or its peer
/// is no friend of ours, `NotFound` when no outbox row has the id, or the storage failed.
pub async fn retry_send(
    host: &dyn FriendHost,
    client_id: &str,
    acknowledges_key_change: bool,
) -> Result<(), FriendError> {
    let outbox = host.outbox()?;
    if let Some(dm) = own_message(host, ConversationType::Dm, client_id).await? {
        if dm.send_state != SendState::Failed {
            return Err(FriendError::Conflict(format!(
                "message {client_id} did not fail"
            )));
        }
        may_write(host, &dm.peer_key).await?;
        if acknowledges_key_change {
            acknowledge_key_change(host, &dm.peer_key).await?;
        }
    }
    if !outbox.retry(client_id).await? {
        return Err(FriendError::NotFound(format!("send {client_id}")));
    }
    super::handshake_order::retried(host, client_id).await;
    tracing::debug!(%client_id, "send retried by the user");
    Ok(())
}

/// The user's Discard of an outbox row by its client id: it settles
/// `failed` and leaves its stream, so the rows behind it go on.
///
/// # Errors
/// `NotFound` when no outbox row has the id, or the storage failed.
pub async fn discard_send(host: &dyn FriendHost, client_id: &str) -> Result<(), FriendError> {
    if !host.outbox()?.discard(client_id).await? {
        return Err(FriendError::NotFound(format!("send {client_id}")));
    }
    Ok(())
}

/// The newest `limit` messages of `conversation`, only those that stand before
/// `before` when given, oldest first.
///
/// # Errors
/// The history could not be read.
pub async fn history(
    host: &dyn FriendHost,
    conversation: ConversationContext,
    limit: u32,
    before: Option<HistoryCursor>,
) -> Result<HistoryPage<DmMessage>, FriendError> {
    use rekindle_db::repo::{history_epochs, messages};
    let owner = state::owner(host)?;
    let ours = owner.clone();
    let read = state::db_call!(host, "read message history", move |conn| {
        let Some(open) = history_epochs::open(conn, &ours, before)? else {
            return Ok(None);
        };
        let before = open.before.as_ref();
        let rows = messages::direct_history(conn, &ours, &conversation, limit, before)?;
        Ok(Some((open.epoch, rows)))
    })
    .await?;
    Ok(match read {
        Some((epoch, rows)) => HistoryPage::Messages {
            epoch,
            messages: rows.into_iter().map(|row| shown(row, &owner)).collect(),
        },
        None => HistoryPage::Reset,
    })
}

/// The latest message of each direct conversation, or of the one with `peer`,
/// newest first.
///
/// # Errors
/// The inbox could not be read.
pub async fn inbox(
    host: &dyn FriendHost,
    peer: Option<String>,
    limit: u32,
) -> Result<Vec<DmInboxEntry>, FriendError> {
    let owner = state::owner(host)?;
    let rows = state::db_call!(host, "read the inbox", move |conn| {
        rekindle_db::repo::messages::dm_inbox(conn, &owner, peer.as_deref(), limit)
    })
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| DmInboxEntry {
            peer_key: row.peer_key,
            sender_key: row.sender_key,
            body: row.body,
            timestamp: row.time.wall_ms_i64(),
            is_read: row.is_read,
        })
        .collect())
}
