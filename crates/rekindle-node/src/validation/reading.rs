//! The fields of a reading request: the conversation, and the messages it
//! names.

use rekindle_ipc::protocol::reading::{MarkRead, MarkUnread};
use rekindle_ipc::protocol::{ReadingRequest, Refusal};
use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::ConversationRef;

use super::rich_messaging::message_id;
use super::{channel, community, hex16, pseudonym, public_key, Checked};

/// The most messages one request names. A frontend sends what was shown at
/// least once a second, and Zulip's client sends its flags in batches of the
/// same size.
const MAX_SEEN: usize = 1000;

pub(super) fn check(request: &ReadingRequest) -> Checked {
    let (of, named) = match request {
        ReadingRequest::MarkRead(MarkRead { conversation, seen }) => match seen {
            Seen::Everything => (conversation, None),
            Seen::Messages(messages) => (conversation, Some(messages.as_slice())),
        },
        ReadingRequest::MarkUnread(MarkUnread { conversation, from }) => {
            (conversation, Some(std::slice::from_ref(from)))
        }
        ReadingRequest::UnreadList(_) => return Ok(()),
    };
    conversation(of)?;
    let Some(named) = named else {
        return Ok(());
    };
    if named.is_empty() || named.len() > MAX_SEEN {
        return Err(Refusal::new(
            400,
            format!("name 1-{MAX_SEEN} messages, got {}", named.len()),
        ));
    }
    named.iter().try_for_each(|message| named_in(of, message))
}

pub(super) fn conversation(conversation: &ConversationRef) -> Checked {
    match conversation {
        ConversationRef::Channel {
            community: c,
            channel: ch,
        } => community(c).and_then(|()| channel(ch)),
        ConversationRef::Thread {
            community: c,
            thread,
        } => community(c).and_then(|()| hex16(thread, "thread id")),
        ConversationRef::Dm { peer_key } => public_key(peer_key, "peer key"),
        ConversationRef::GroupDm { group_id } => hex16(group_id, "group id"),
    }
}

/// A message is named by its author as its conversation knows them.
fn named_in(conversation: &ConversationRef, message: &MessageRef) -> Checked {
    match conversation {
        ConversationRef::Channel { .. } | ConversationRef::Thread { .. } => {
            pseudonym(&message.author, "author")?;
        }
        ConversationRef::Dm { .. } | ConversationRef::GroupDm { .. } => {
            public_key(&message.author, "author")?;
        }
    }
    message_id(&message.message_id)
}

#[cfg(test)]
#[path = "reading_tests.rs"]
mod tests;
