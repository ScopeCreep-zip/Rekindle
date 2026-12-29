//! A direct message's local echo: the `messages` row written with its outbox
//! row.

use rekindle_db::repo::messages::NewDm;
use rekindle_types::draft::SentDraft;
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::SendState;
use rekindle_types::subscription_events::ConversationContext;

/// A direct message's local echo, written with its row; its client id is
/// the row's and it starts `queued`. It has no time: the outbox stamps it
/// where its stream number is given out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmEcho {
    pub conversation: ConversationContext,
    pub sender_key: String,
    pub body: String,
    pub reply_to: Option<String>,
    /// The timer the message carries (plan E7.1); the outbox's append
    /// sets our copy's `expire_at` from it.
    pub expire_seconds: u32,
    /// The draft it was typed as, emptied with the row's commit.
    pub draft: Option<SentDraft>,
}

impl DmEcho {
    /// The row it is stored as, written at `time` under `client_id`.
    pub(super) fn row<'a>(
        &'a self,
        owner_key: &'a str,
        client_id: &'a str,
        time: HybridTime,
    ) -> NewDm<'a> {
        NewDm {
            owner_key,
            peer_key: self.conversation.id(),
            conversation_type: self.conversation.kind(),
            expire_seconds: self.expire_seconds,
            expire_at: None,
            sender_key: &self.sender_key,
            body: &self.body,
            time,
            message_id: client_id,
            reply_to: self.reply_to.as_deref(),
            send_state: SendState::Queued,
            stream_place: None,
        }
    }
}
