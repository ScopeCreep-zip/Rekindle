//! What writing, and an action on messages, asks of the Host. Whether an
//! action may run is [`Action::refusal`]; what is typed is the composer's.

use rekindle_ipc::protocol::{
    dm, group_dm, outbox, ChannelMessageRequest, CommunityRequest, FollowingRequest, IpcRequest,
    PinRequest, ReadingRequest, RichRequest,
};
use rekindle_types::draft::Draft;
use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::ConversationRef;

use crate::input::action::Action;
use crate::store::message::Message;
use crate::store::Store;

/// The requests that do `action` to `rows` of `of`, the oldest first; none
/// for an action that needs something more, or asks nothing.
#[must_use]
pub fn requests(
    action: Action,
    of: &ConversationRef,
    rows: &[&Message],
    store: &Store,
) -> Vec<IpcRequest> {
    let own_sends = |request: fn(String) -> IpcRequest| -> Vec<IpcRequest> {
        rows.iter()
            .filter(|row| row.own)
            .filter_map(|row| row.outbox_id())
            .map(|id| request(id.to_owned()))
            .collect()
    };
    match action {
        Action::Delete => delete(of, rows),
        Action::PinMessage => pin(of, rows).into_iter().collect(),
        Action::Retry => own_sends(|client_id| outbox::Retry { client_id }.into()),
        Action::Discard => own_sends(|client_id| outbox::Discard { client_id }.into()),
        Action::MarkRead => vec![read(of.clone(), Seen::Everything)],
        Action::MarkUnread => rows
            .first()
            .and_then(|row| row.reference())
            .map(|from| {
                IpcRequest::Reading(ReadingRequest::MarkUnread {
                    conversation: of.clone(),
                    from,
                })
            })
            .into_iter()
            .collect(),
        Action::FollowThread => follow(of, store).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Send `draft`, which the Host holds at `revision`.
#[must_use]
pub fn send(of: ConversationRef, draft: Draft, revision: u64, also_to_channel: bool) -> IpcRequest {
    let (body, reply_to, draft) = (draft.text, draft.reply_to, Some(revision));
    match of {
        ConversationRef::Channel { community, channel } => {
            let request = ChannelMessageRequest::ChannelSend {
                community,
                channel,
                body,
                reply_to,
                draft,
            };
            IpcRequest::Community(CommunityRequest::Messages(request))
        }
        ConversationRef::Thread { community, thread } => {
            let request = RichRequest::ThreadSend {
                community,
                thread_id: thread,
                body,
                also_to_channel,
                draft,
            };
            IpcRequest::Community(CommunityRequest::Rich(request))
        }
        ConversationRef::Dm { peer_key } => dm::Send {
            peer_key,
            body,
            reply_to,
            draft,
        }
        .into(),
        ConversationRef::GroupDm { group_id } => group_dm::Send {
            group_id,
            body,
            reply_to,
            draft,
        }
        .into(),
    }
}

/// Tell the Host whether the composer of `of` holds text. It decides what
/// others are shown. A thread shows nobody typing.
#[must_use]
pub fn typing(of: &ConversationRef, typing: bool) -> Option<IpcRequest> {
    Some(match of.clone() {
        ConversationRef::Channel { community, channel } => {
            let request = ChannelMessageRequest::ChannelTyping {
                community,
                channel,
                typing,
            };
            IpcRequest::Community(CommunityRequest::Messages(request))
        }
        ConversationRef::Dm { peer_key } => dm::Typing { peer_key, typing }.into(),
        ConversationRef::GroupDm { group_id } => group_dm::Typing { group_id, typing }.into(),
        ConversationRef::Thread { .. } => return None,
    })
}

/// These messages were on screen to their end.
#[must_use]
pub fn seen(of: &ConversationRef, rows: &[MessageRef]) -> IpcRequest {
    read(of.clone(), Seen::Messages(rows.to_vec()))
}

fn read(conversation: ConversationRef, seen: Seen) -> IpcRequest {
    IpcRequest::Reading(ReadingRequest::MarkRead { conversation, seen })
}

/// Our own messages are deleted; what others wrote is removed.
fn delete(of: &ConversationRef, rows: &[&Message]) -> Vec<IpcRequest> {
    let ConversationRef::Channel { community, channel } = of else {
        return Vec::new();
    };
    let ids = |own: bool| -> Vec<String> {
        rows.iter()
            .filter(|row| row.own == own)
            .filter_map(|row| row.id.clone())
            .collect()
    };
    let (channel, community) = (channel.clone(), community.clone());
    let mut requests: Vec<ChannelMessageRequest> = ids(true)
        .into_iter()
        .map(|message_id| ChannelMessageRequest::ChannelMessageDelete {
            channel: channel.clone(),
            message_id,
        })
        .collect();
    let mut theirs = ids(false);
    if theirs.len() > 1 {
        requests.push(ChannelMessageRequest::ChannelMessageBulkDelete {
            community,
            channel,
            message_ids: theirs,
            reason: None,
        });
    } else if let Some(message_id) = theirs.pop() {
        requests.push(ChannelMessageRequest::ChannelMessageAdminDelete {
            community,
            channel,
            message_id,
            reason: None,
        });
    }
    requests
        .into_iter()
        .map(|request| IpcRequest::Community(CommunityRequest::Messages(request)))
        .collect()
}

fn pin(of: &ConversationRef, rows: &[&Message]) -> Option<IpcRequest> {
    let ConversationRef::Channel { community, channel } = of else {
        return None;
    };
    let row = rows.last()?;
    let (community, channel_id, message_id) = (community.clone(), channel.clone(), row.id.clone()?);
    Some(IpcRequest::Community(CommunityRequest::Pins(
        if row.pinned {
            PinRequest::MessageUnpin {
                community,
                channel_id,
                message_id,
            }
        } else {
            PinRequest::MessagePin {
                community,
                channel_id,
                message_id,
            }
        },
    )))
}

fn follow(of: &ConversationRef, store: &Store) -> Option<IpcRequest> {
    let ConversationRef::Thread { community, thread } = of else {
        return None;
    };
    let follows = store
        .followed
        .iter()
        .any(|held| held.community == *community && held.thread_id == *thread);
    Some(IpcRequest::Following(FollowingRequest::ThreadFollow {
        community: community.clone(),
        thread_id: thread.clone(),
        following: !follows,
    }))
}

/// Add our reaction to `row`, or take it off when it is there.
#[must_use]
pub fn react(
    of: &ConversationRef,
    row: &Message,
    emoji: String,
    store: &Store,
) -> Option<IpcRequest> {
    let ConversationRef::Channel { community, channel } = of else {
        return None;
    };
    let me = store.community(community)?.view.my_pseudonym_key.as_ref()?;
    let ours = row
        .reactions
        .iter()
        .any(|group| group.emoji == emoji && group.reactors.contains(me));
    let (community, channel_id, message_id) = (community.clone(), channel.clone(), row.id.clone()?);
    Some(IpcRequest::Community(CommunityRequest::Rich(if ours {
        RichRequest::ReactionRemove {
            community,
            channel_id,
            message_id,
            emoji,
        }
    } else {
        RichRequest::ReactionAdd {
            community,
            channel_id,
            message_id,
            emoji,
        }
    })))
}

/// Open a thread about `row`, called by how it begins.
#[must_use]
pub fn thread(of: &ConversationRef, row: &Message) -> Option<IpcRequest> {
    let ConversationRef::Channel { community, channel } = of else {
        return None;
    };
    let request = RichRequest::ThreadCreate {
        community: community.clone(),
        channel_id: channel.clone(),
        name: None,
        starter: row.reference()?,
        forum_tag: None,
        auto_archive_seconds: None,
    };
    Some(IpcRequest::Community(CommunityRequest::Rich(request)))
}

/// Save the file of `row` at `path`.
#[must_use]
pub fn download(of: &ConversationRef, row: &Message, path: String) -> Option<IpcRequest> {
    let ConversationRef::Channel { community, channel } = of else {
        return None;
    };
    let request = PinRequest::AttachmentDownload {
        community: community.clone(),
        channel_id: channel.clone(),
        attachment_id: row.file.as_ref()?.attachment_id.clone(),
        path,
    };
    Some(IpcRequest::Community(CommunityRequest::Pins(request)))
}
