//! `WorkspaceEvent` and unread samples. Both name a conversation, and every
//! kind of conversation appears in each.

use rekindle_types::attention::Unread;
use rekindle_types::subscription_events::{
    ConversationRef, SubscriptionEvent, UnreadContext, UnreadIn, WorkspaceEvent,
};

use crate::{channel, community, id, pk, Sample};

pub const NAMES: &[&str] = &[
    "sessionChanged",
    "sessionsChanged",
    "draftChanged",
    "threadFollowChanged",
];

pub const NESTED: &[&str] = &[
    "ConversationRef.channel",
    "ConversationRef.thread",
    "ConversationRef.dm",
    "ConversationRef.groupDm",
];

pub const UNREAD_NAMES: &[&str] = &["unreadChanged"];

pub const UNREAD_NESTED: &[&str] = &[
    "ConversationRef.channel",
    "ConversationRef.thread",
    "ConversationRef.dm",
    "ConversationRef.groupDm",
    "UnreadContext.friendRequests",
];

pub fn variant_name(e: &WorkspaceEvent) -> &'static str {
    match e {
        WorkspaceEvent::SessionChanged { .. } => "sessionChanged",
        WorkspaceEvent::SessionListStale => "sessionsChanged",
        WorkspaceEvent::DraftChanged { .. } => "draftChanged",
        WorkspaceEvent::ThreadFollowChanged { .. } => "threadFollowChanged",
    }
}

pub fn conversation_name(conversation: &ConversationRef) -> &'static str {
    match conversation {
        ConversationRef::Channel { .. } => "ConversationRef.channel",
        ConversationRef::Thread { .. } => "ConversationRef.thread",
        ConversationRef::Dm { .. } => "ConversationRef.dm",
        ConversationRef::GroupDm { .. } => "ConversationRef.groupDm",
    }
}

pub fn nested_names(e: &WorkspaceEvent) -> Vec<&'static str> {
    match e {
        WorkspaceEvent::DraftChanged { conversation, .. } => {
            vec![conversation_name(conversation)]
        }
        WorkspaceEvent::SessionChanged { .. }
        | WorkspaceEvent::SessionListStale
        | WorkspaceEvent::ThreadFollowChanged { .. } => vec![],
    }
}

pub fn unread_context_name(context: &UnreadContext) -> &'static str {
    match context {
        UnreadContext::Conversation(conversation) => conversation_name(conversation),
        UnreadContext::FriendRequests => "UnreadContext.friendRequests",
    }
}

fn conversations() -> [(&'static str, ConversationRef); 4] {
    [
        (
            "channel",
            ConversationRef::channel(&community(), &channel()),
        ),
        (
            "thread",
            ConversationRef::thread(&community(), &id("", '6')),
        ),
        ("dm", ConversationRef::dm(&pk('b'))),
        ("groupDm", ConversationRef::group(&id("", '9'))),
    ]
}

pub fn samples() -> Vec<Sample> {
    let ev = |name: &str, e| (format!("workspace.{name}"), SubscriptionEvent::Workspace(e));
    let mut all = vec![
        ev(
            "sessionChanged",
            WorkspaceEvent::SessionChanged {
                session: id("", '1'),
                revision: 42,
            },
        ),
        ev("sessionsChanged", WorkspaceEvent::SessionListStale),
        ev(
            "threadFollowChanged",
            WorkspaceEvent::ThreadFollowChanged {
                community: community(),
                thread_id: id("", '6'),
                following: true,
            },
        ),
    ];
    all.extend(conversations().map(|(name, conversation)| {
        ev(
            &format!("draftChanged.{name}"),
            WorkspaceEvent::DraftChanged {
                conversation,
                revision: 7,
            },
        )
    }));
    all
}

pub fn unread_samples() -> Vec<Sample> {
    let ev = |name: &str, context, unread| {
        (
            format!("unreadChanged.unreadChanged.{name}"),
            SubscriptionEvent::UnreadChanged(UnreadIn { context, unread }),
        )
    };
    let mut all = vec![ev(
        "friendRequests",
        UnreadContext::FriendRequests,
        Unread {
            direct: 1,
            ..Unread::default()
        },
    )];
    all.extend(conversations().map(|(name, conversation)| {
        ev(
            name,
            UnreadContext::Conversation(conversation),
            Unread {
                messages: 3,
                direct: 0,
                mentions: 1,
            },
        )
    }));
    all
}
