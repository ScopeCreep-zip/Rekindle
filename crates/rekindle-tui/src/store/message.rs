//! One row of a conversation, in the one form every pane draws, whichever of
//! the four kinds of conversation it is in and whether a page or a live event
//! brought it.

use rekindle_types::dto::channel_message::{
    ChannelMessageView, MessageAttachment, MessagePoll, PostAdmission, ReactionGroup,
};
use rekindle_types::dto::dm::DmMessage;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::message::{DeliveryRetry, SendState};
use rekindle_types::read_position::MessageRef;
use rekindle_types::subscription_events::ChannelMessageEvent;
use rekindle_types::thread::{thread_reply_id, ThreadReplyRef};

use crate::text::Safe;

/// What a row says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Text(Safe),
    /// A rule hid it. It is shown when the user asks.
    Hidden(Safe),
    /// The key it is sealed with has not arrived.
    AwaitsKey,
    /// There is no text to show, for this reason in the Host's words.
    Withheld(Safe),
    /// A moderator removed it: their name in this community, by pseudonym.
    RemovedBy(String),
    /// Some of this author's messages before here may be missing.
    Gap,
    /// This author set the disappearing timer, in seconds; 0 is off.
    Timer(u32),
}

/// A direct or group message as its live event brings it.
pub struct Direct<'a> {
    pub id: Option<String>,
    pub author: String,
    pub own: bool,
    pub at: i64,
    /// `None` when it could not be decrypted.
    pub text: Option<&'a str>,
    /// A rule hid it.
    pub hidden: bool,
    pub reply_to: Option<String>,
}

/// A message, or a line that stands among the messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub place: HistoryPlace,
    /// Its author's own id for it; none for a line that is not a message.
    pub id: Option<String>,
    /// The author's key or pseudonym.
    pub author: String,
    pub own: bool,
    pub body: Body,
    /// When its author wrote it, in milliseconds.
    pub at: i64,
    pub state: SendState,
    /// Why it was not sent.
    pub failure: Option<Safe>,
    pub retry: Option<DeliveryRetry>,
    pub edited: bool,
    pub pinned: bool,
    pub reply_to: Option<String>,
    pub forwarded_from: Option<Safe>,
    /// The thread reply that it shows in the channel too.
    pub repeats: Option<ThreadReplyRef>,
    pub reactions: Vec<ReactionGroup>,
    pub poll: Option<MessagePoll>,
    pub file: Option<MessageAttachment>,
    /// When it disappears, in milliseconds.
    pub expires_at: Option<i64>,
}

impl Message {
    fn new(place: HistoryPlace, author: String, at: i64, body: Body) -> Self {
        Self {
            place,
            id: None,
            author,
            own: false,
            body,
            at,
            state: SendState::Delivered,
            failure: None,
            retry: None,
            edited: false,
            pinned: false,
            reply_to: None,
            forwarded_from: None,
            repeats: None,
            reactions: Vec::new(),
            poll: None,
            file: None,
            expires_at: None,
        }
    }

    /// The row a history gap leaves.
    #[must_use]
    pub fn gap(place: HistoryPlace) -> Self {
        let (author, at) = (place.author.clone(), place.time.wall_ms_i64());
        Self::new(place, author, at, Body::Gap)
    }

    /// The line a change of the disappearing timer leaves.
    #[must_use]
    pub fn timer(place: HistoryPlace, id: String, set_by: String, at: i64, seconds: u32) -> Self {
        Self {
            id: Some(id),
            ..Self::new(place, set_by, at, Body::Timer(seconds))
        }
    }

    /// A thread reply as its event tells it, which is always readable.
    #[must_use]
    pub fn reply(place: HistoryPlace, id: String, author: String, own: bool, body: &str) -> Self {
        let at = place.time.wall_ms_i64();
        Self {
            id: Some(id),
            own,
            state: if own {
                SendState::Queued
            } else {
                SendState::Delivered
            },
            ..Self::new(place, author, at, Body::Text(Safe::block(body)))
        }
    }

    #[must_use]
    pub fn direct(place: HistoryPlace, message: Direct<'_>) -> Self {
        let body = match message.text.map(Safe::block) {
            Some(text) if message.hidden => Body::Hidden(text),
            Some(text) => Body::Text(text),
            None => Body::Withheld(Safe::line("This message could not be decrypted.")),
        };
        Self {
            id: message.id,
            own: message.own,
            reply_to: message.reply_to,
            ..Self::new(place, message.author, message.at, body)
        }
    }

    /// The post a channel's live event brings, `me` being our pseudonym
    /// there. `None` for any other event.
    #[must_use]
    pub fn from_event(event: &ChannelMessageEvent, me: &str) -> Option<Self> {
        let ChannelMessageEvent::New {
            message_id,
            sender_pseudonym,
            place,
            timestamp,
            body,
            reply_to_message_id,
            forwarded_from_name,
            broadcast_of,
            automod_blurred,
            undecryptable,
            ..
        } = event
        else {
            return None;
        };
        let body = match (body, undecryptable) {
            (Some(text), _) if *automod_blurred => Body::Hidden(Safe::block(text)),
            (Some(text), _) => Body::Text(Safe::block(text)),
            (None, Some(why)) => Body::Withheld(Safe::block(&why.reason_text)),
            (None, None) => Body::AwaitsKey,
        };
        let own = sender_pseudonym == me;
        let at = i64::try_from(*timestamp).unwrap_or(i64::MAX);
        Some(Self {
            id: Some(message_id.clone()),
            own,
            state: if own {
                SendState::Queued
            } else {
                SendState::Delivered
            },
            reply_to: reply_to_message_id.clone(),
            forwarded_from: forwarded_from_name.as_deref().map(Safe::line),
            repeats: broadcast_of.clone(),
            ..Self::new(place.clone(), sender_pseudonym.clone(), at, body)
        })
    }

    /// The message, as reading and marking unread name it.
    #[must_use]
    pub fn reference(&self) -> Option<MessageRef> {
        Some(MessageRef {
            author: self.author.clone(),
            message_id: self.id.clone()?,
        })
    }

    /// Its id as the outbox knows it. A thread names a reply by its author
    /// too, and the outbox by our id alone.
    #[must_use]
    pub fn outbox_id(&self) -> Option<&str> {
        let id = self.id.as_deref()?;
        Some(thread_reply_id(&self.author, id).unwrap_or(id))
    }

    /// The text, unless it is hidden or there is none.
    #[must_use]
    pub const fn text(&self) -> Option<&Safe> {
        match &self.body {
            Body::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Whether it is something somebody said, not a line about the
    /// conversation.
    #[must_use]
    pub const fn is_message(&self) -> bool {
        !matches!(self.body, Body::Gap | Body::Timer(_))
    }
}

impl From<ChannelMessageView> for Message {
    fn from(view: ChannelMessageView) -> Self {
        let body = if view.history_gap_through.is_some() {
            Body::Gap
        } else if let Some(moderator) = view.removed_by {
            Body::RemovedBy(moderator)
        } else if let Some(why) = view.undecryptable {
            Body::Withheld(Safe::block(&why.reason_text))
        } else if let Some(admission) = view.admission {
            Body::Withheld(Safe::block(match &admission {
                PostAdmission::Pending { text } => text,
                PostAdmission::Refused { reason_text, .. } => reason_text,
            }))
        } else if view.decryption_failed {
            Body::AwaitsKey
        } else if view.automod_blurred {
            Body::Hidden(Safe::block(&view.body))
        } else {
            Body::Text(Safe::block(&view.body))
        };
        Self {
            id: view.server_message_id,
            own: view.is_own,
            state: view.send_state,
            failure: view.failure_reason.as_deref().map(Safe::line),
            edited: view.edited_at.is_some(),
            pinned: view.pinned.unwrap_or_default(),
            reply_to: view.reply_to_id,
            forwarded_from: view.forwarded_from_name.as_deref().map(Safe::line),
            repeats: view.broadcast_of,
            reactions: view.reactions.unwrap_or_default(),
            poll: view.poll,
            file: view.attachment,
            ..Self::new(view.place, view.sender_id, view.timestamp, body)
        }
    }
}

impl From<DmMessage> for Message {
    fn from(message: DmMessage) -> Self {
        let body = if message.history_gap_through.is_some() {
            Body::Gap
        } else if let Some(seconds) = message.timer_notice_seconds {
            Body::Timer(seconds)
        } else {
            Body::Text(Safe::block(&message.body))
        };
        Self {
            id: message.message_id,
            own: message.is_own,
            state: message.send_state,
            reply_to: message.reply_to_id,
            expires_at: message.expire_at,
            ..Self::new(message.place, message.sender_id, message.timestamp, body)
        }
    }
}
