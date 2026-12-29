//! What an author writes on its channel outbox: the bodies a signed
//! `OutboxEntry` carries.
//!
//! A body holds only what is its own. When it was written and its place in
//! the author's stream are the signed entry's (`OutboxEntry::time` and
//! `stream_place`), and are not repeated here: an author's ops are ordered by
//! that place, a conversation by that time.

use rekindle_types::base64_bytes;
use rekindle_types::epoch::StreamPlace;
use serde::{Deserialize, Serialize};

/// A message.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelMessage {
    /// Sender's pseudonym public key (hex).
    pub sender_pseudonym: String,
    /// Encrypted message body (MEK-encrypted).
    #[serde(with = "base64_bytes")]
    pub ciphertext: Vec<u8>,
    /// MEK generation used for encryption.
    pub mek_generation: u64,
    /// The message id of the message this one replies to, when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// A thread reply's revival of a manually archived thread: the hex op
    /// hash of the `ThreadArchived` its author saw standing when it replied.
    /// It revives exactly that archive, never a later one (architecture §4.6
    /// "any new message ... implicitly unarchives it").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revives: Option<String>,
    /// Unique message ID (for deduplication).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    /// The file offered with the message (architecture §28.9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<rekindle_types::attachment::AttachmentOffer>,
    /// VOICE_MESSAGE=0x10, SUPPRESS_NOTIFICATIONS=0x20, etc. See
    /// `rekindle_types::channel::flags`.
    #[serde(default)]
    pub flags: u32,
    /// Who the message mentions (architecture §28.5), so a reader can judge
    /// its notifications. `@everyone` and `@here` are in `flags`; readers
    /// refuse those bits from a sender without `MENTION_EVERYONE` (§9.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentioned_pseudonyms: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentioned_roles: Vec<String>,
}

/// A reaction added or removed. Readers keep the author's latest for a
/// message and expression.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelReaction {
    /// Target message ID.
    pub message_id: String,
    /// Unicode emoji or `custom:{expression_id_hex}`.
    pub expression: String,
    /// true = add, false = remove.
    pub added: bool,
}

/// A poll its author attached to a message.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPollCreate {
    /// The creator's nonce: the poll's id is derived from the creator's
    /// pseudonym and it (`rekindle_channel::poll_id_of`), so a create by
    /// any other member names another poll.
    pub nonce: [u8; 16],
    /// Message the poll is attached to.
    pub message_id: String,
    pub question: String,
    pub answers: Vec<String>,
    pub multi_select: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
}

/// A vote. The voter's latest on the poll counts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPollVote {
    /// Stable poll ID.
    pub poll_id: [u8; 16],
    /// Selected answer indices.
    pub selected_answers: Vec<u8>,
}

/// A poll close entry on its author's channel outbox (plan E3.3). The
/// close names, for each voter its author counted, the stream place of that
/// voter's vote, so readers count exactly those votes: a vote's validity
/// against the close is the closer's view of each voter's stream, never a
/// time (the departure-head pattern).
/// A close names more voters than one entry holds (one sealed page, plan
/// E3.3 `EntryTooLarge`), so it is `parts` entries sharing `close_id`, each
/// naming its share of the voters; readers apply it once every part is read.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPollClose {
    /// Stable poll ID.
    pub poll_id: [u8; 16],
    /// The close this part belongs to.
    pub close_id: [u8; 16],
    /// This part's index, below `parts`.
    pub part: u16,
    /// How many parts the close has (at least one).
    pub parts: u16,
    /// This part's share of the votes the close counts, one per voter.
    pub counted: Vec<ChannelPollCounted>,
}

/// One voter's vote a poll close counts: the voter's pseudonym hex and the
/// place in the voter's stream of the vote counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPollCounted {
    pub voter: String,
    pub stream_place: StreamPlace,
}

/// A hand raised or lowered on a voice stage. The author's latest stands.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelHandRaise {
    /// true = raise hand, false = lower hand.
    pub raised: bool,
}

/// Which chunks of an attachment the author holds (architecture §28.9).
/// Downloaders read these to find sources; the author's latest stands.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelAttachmentCached {
    pub attachment_id: [u8; 16],
    /// LSB-first bit per chunk; length = `ceil(chunk_count / 8)`.
    #[serde(with = "base64_bytes")]
    pub chunk_bitmap: Vec<u8>,
    /// Total chunks of the file. Receivers reject entries whose bitmap
    /// length does not match `ceil(chunk_count / 8)`.
    pub chunk_count: u32,
    pub author_pseudonym: String,
}

/// A message forwarded from another channel.
///
/// The source's body is sealed again under this channel's key, so its
/// members can read it without the source's. `original_author` is kept to
/// name the author; pseudonyms are derived per community, so it does not
/// link them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelForward {
    /// Forwarder's pseudonym public key (hex) in the destination community.
    pub sender_pseudonym: String,
    /// Source message id (string form, e.g. `"msg_<uuid>"`).
    pub original_message_id: String,
    /// Source channel id (hex, 16 bytes).
    pub original_channel_id: String,
    /// Source author's pseudonym (hex, 32 bytes) for display only.
    pub original_author: String,
    /// Source body re-encrypted with the destination channel's MEK.
    #[serde(with = "base64_bytes")]
    pub content_snapshot: Vec<u8>,
    /// MEK generation used for `content_snapshot`.
    pub mek_generation: u64,
    /// Unique forward id (for deduplication on the destination channel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

/// The author's own thread reply, shown in the thread's channel as well
/// ("also send to channel"). It is an entry of its own because an entry is
/// sealed for one stream, and a thread is another stream than its channel.
///
/// It carries no mentions: the reply in the thread does, and one reply alerts
/// a member once.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelBroadcast {
    /// The reply's body, sealed for the channel.
    #[serde(with = "base64_bytes")]
    pub ciphertext: Vec<u8>,
    /// The text key generation `ciphertext` is sealed under.
    pub mek_generation: u64,
    /// This post's own id in the channel.
    pub message_id: String,
    /// The reply it shows.
    pub reply: rekindle_types::thread::ThreadReplyRef,
}

/// The author's edit of its own message `message_id` (plan E3.3, rule E1):
/// valid only from the message's author, whose latest wins. The body is
/// sealed at the edit entry's own position, not the message's.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelEdit {
    /// The edited message.
    pub message_id: String,
    /// The new body (sealed under the channel text key).
    #[serde(with = "base64_bytes")]
    pub ciphertext: Vec<u8>,
    /// The text key generation `ciphertext` is sealed under.
    pub mek_generation: u64,
}

/// The author's tombstone of its own message `message_id` (plan E3.3, rule
/// E3): allowed at any time and final, it purges every revision and later
/// edits are refused. The old ciphertext stays in the author's record and
/// in peers' copies, so it is "deleted for members", never erased (E4).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDelete {
    /// The deleted message.
    pub message_id: String,
}

/// The body of one entry of an author's channel outbox.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ChannelRecordEntry {
    Message(ChannelMessage),
    Forward(ChannelForward),
    Broadcast(ChannelBroadcast),
    AttachmentCached(ChannelAttachmentCached),
    Reaction(ChannelReaction),
    PollCreate(ChannelPollCreate),
    PollVote(ChannelPollVote),
    PollClose(ChannelPollClose),
    HandRaise(ChannelHandRaise),
    Edit(ChannelEdit),
    Delete(ChannelDelete),
}
