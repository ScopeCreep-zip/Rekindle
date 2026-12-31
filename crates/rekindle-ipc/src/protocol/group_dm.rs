//! Group DMs (plan E2.6), carried as `IpcRequest::GroupDm`: create a group
//! of us and two to seven friends, answer its invite, rename it, invite
//! more friends, send and read its messages, and leave it. The group's game
//! lobby (`IpcRequest::Lobby`) and the disappearing timer a group shares
//! with a 1:1 DM (`IpcRequest::Disappearing`) are domains of their own.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)).

use rekindle_types::dto::dm::DmMessage;
use rekindle_types::dto::group_dm::GroupDmView;
use rekindle_types::history_place::{HistoryCursor, HistoryPage};

use super::request::{domain, request};
use super::AgentCapability::{ImHistory, ImWrite};

request! {
    /// Create a group named `name` of us and `members` (2-7 friends' keys);
    /// the answer is its id. `origin_peer`: the member whose chat it was
    /// created from (SK2-G §6, the room attached to that chat).
    Create { name: String, members: Vec<String>, origin_peer: Option<String> },
    "GroupDmCreate", Write, Authenticated, Some(ImWrite) => String
}

/// The name is the user's words and the origin names a chat: the name's
/// length, how many members, and whether there is an origin.
impl std::fmt::Debug for Create {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Create")
            .field("name_len", &self.name.chars().count())
            .field("members", &self.members.len())
            .field("has_origin", &self.origin_peer.is_some())
            .finish()
    }
}

request! {
    /// Accept the pending invite to `group_id` (32 hex).
    #[derive(Debug)]
    Accept { group_id: String },
    "GroupDmAccept", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// Decline the pending invite to `group_id`.
    #[derive(Debug)]
    Decline { group_id: String },
    "GroupDmDecline", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// Leave `group_id`; every other member rotates its key.
    #[derive(Debug)]
    Leave { group_id: String },
    "GroupDmLeave", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// Rename `group_id` (its creator only; 1-`MAX_NAME_CHARS` characters);
    /// every member is told through our group chain.
    Rename { group_id: String, name: String },
    "GroupDmRename", Write, Authenticated, Some(ImWrite) => ()
}

/// The name is the user's words: its length only.
impl std::fmt::Debug for Rename {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rename")
            .field("group_id", &self.group_id)
            .field("name_len", &self.name.chars().count())
            .finish()
    }
}

request! {
    /// Invite friends into `group_id` (creator only, at most 8; E7.2 G8).
    Invite { group_id: String, members: Vec<String> },
    "GroupDmInvite", Write, Authenticated, Some(ImWrite) => ()
}

/// How many are invited, not who.
impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invite")
            .field("group_id", &self.group_id)
            .field("members", &self.members.len())
            .finish()
    }
}

request! {
    /// Send `body` to `group_id`, a reply to `reply_to` (the parent's
    /// client id) when given; the answer is the message's client id once
    /// its row and local echo are committed (`queued`, then
    /// `GroupDmEvent::SendStatus`). `draft` is the revision of the group's
    /// draft this was typed as, as in `dm::Send`.
    Send { group_id: String, body: String, reply_to: Option<String>, draft: Option<u64> },
    "GroupDmSend", Write, Authenticated, Some(ImWrite) => String
}

/// The body is the user's words: its length only.
impl std::fmt::Debug for Send {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Send")
            .field("group_id", &self.group_id)
            .field("body_len", &self.body.len())
            .field("reply_to", &self.reply_to)
            .field("draft", &self.draft)
            .finish()
    }
}

request! {
    /// The draft to `group_id` changed: `typing` is whether it holds text.
    /// The Host decides what goes out, as for `dm::Typing`.
    #[derive(Debug)]
    Typing { group_id: String, typing: bool },
    "GroupDmTyping", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// Every group we are in and every invite we have not answered.
    #[derive(Debug)]
    List,
    "GroupDmList", Query, Authenticated, Some(ImHistory) => Vec<GroupDmView>
}

request! {
    /// The newest `limit` messages of `group_id`, only those that stand
    /// before `before` when given, oldest first.
    Messages { group_id: String, limit: u32, before: Option<HistoryCursor> },
    "GroupDmMessages", Query, Authenticated, Some(ImHistory) => HistoryPage<DmMessage>
}

/// A cursor names a place in the conversation: whether there is one only.
impl std::fmt::Debug for Messages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Messages")
            .field("group_id", &self.group_id)
            .field("limit", &self.limit)
            .field("older", &self.before.is_some())
            .finish()
    }
}

domain! {
    /// A group-DM request. The order is the wire: a request is added at the
    /// end.
    GroupDmRequest in GroupDm {
        Create,
        Accept,
        Decline,
        Leave,
        Rename,
        Invite,
        Send,
        Typing,
        List,
        Messages,
    }
}
