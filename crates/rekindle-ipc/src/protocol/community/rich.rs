//! The reactions, threads and polls (plan E3.1), carried as `CommunityRequest::Rich`.

use rekindle_types::dto::channel_message::ChannelMessageView;
use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use rekindle_types::read_position::MessageRef;
use rekindle_types::thread::{ForumPostCreated, ThreadInfo, ThreadReplyOutcome};

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// React to a channel message with an expression.
    ReactionAdd {
        community: String,
        channel_id: String,
        message_id: String,
        emoji: String,
    },
    "ReactionAdd", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// Take our reaction off a channel message.
    ReactionRemove {
        community: String,
        channel_id: String,
        message_id: String,
        emoji: String,
    },
    "ReactionRemove", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// Open a thread about the channel message `starter`; answered with its
    /// id. Without a `name` it is called by how that message begins.
    ThreadCreate {
        community: String,
        channel_id: String,
        name: Option<String>,
        starter: MessageRef,
        forum_tag: Option<String>,
        auto_archive_seconds: Option<u64>,
    },
    "ThreadCreate", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => String
}

request! {
    /// Archive a thread.
    #[derive(Debug)]
    ThreadArchive {
        community: String,
        thread_id: String,
    },
    "ThreadArchive", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// Reopen an archived thread.
    #[derive(Debug)]
    ThreadUnarchive {
        community: String,
        thread_id: String,
    },
    "ThreadUnarchive", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// A channel's threads, the most recently active first.
    #[derive(Debug)]
    ThreadList {
        community: String,
        channel_id: String,
    },
    "ThreadList", Query, Authenticated, Some(AgentCapability::ChannelsHistory)
        => Vec<ThreadInfo>
}

request! {
    /// A channel's threads that are not archived.
    #[derive(Debug)]
    ThreadListActive {
        community: String,
        channel_id: String,
    },
    "ThreadListActive", Query, Authenticated, Some(AgentCapability::ChannelsHistory)
        => Vec<ThreadInfo>
}

request! {
    /// The latest `limit` messages of a thread, only those that stand before
    /// `before` when given. Answered with a `HistoryPage` of
    /// `ChannelMessageView`.
    ThreadMessages {
        community: String,
        thread_id: String,
        limit: u32,
        before: Option<HistoryCursor>,
    },
    "ThreadMessages", Query, Authenticated, Some(AgentCapability::ChannelsHistory)
        => HistoryPage<ChannelMessageView>
}

impl std::fmt::Debug for ThreadMessages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            community,
            thread_id,
            limit,
            before,
        } = self;
        f.debug_struct("ThreadMessages")
            .field("community", community)
            .field("thread_id", thread_id)
            .field("limit", limit)
            .field("older", &before.is_some())
            .finish()
    }
}

request! {
    /// Post `body` to a thread, and to the thread's channel too when
    /// `also_to_channel`. Answered with `ThreadReplyOutcome`. When the channel
    /// would refuse the post, neither is sent.
    ThreadSend {
        community: String,
        thread_id: String,
        body: String,
        also_to_channel: bool,
        /// The revision of the thread's draft this was typed as, as in
        /// `dm::Send`.
        draft: Option<u64>,
    },
    "ThreadSend", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ThreadReplyOutcome
}

request! {
    /// Open a forum post: a thread in a forum channel and its starter, one
    /// outcome (plan E3.3, FT1); answered with `ForumPostCreated`.
    CreateForumPost {
        community: String,
        channel_id: String,
        title: String,
        forum_tag: Option<String>,
        body: String,
    },
    "CreateForumPost", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ForumPostCreated
}

request! {
    /// Attach a poll to our message; answered with the poll's id.
    PollCreate {
        community: String,
        channel_id: String,
        message_id: String,
        question: String,
        answers: Vec<String>,
        multi_select: bool,
        duration_seconds: Option<u64>,
    },
    "PollCreate", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => String
}

request! {
    /// Vote in a poll (our latest vote counts).
    #[derive(Debug)]
    PollVote {
        community: String,
        channel_id: String,
        poll_id: String,
        selected_answers: Vec<u8>,
    },
    "PollVote", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// Close a poll (its author, or a member who manages messages).
    #[derive(Debug)]
    PollClose {
        community: String,
        channel_id: String,
        poll_id: String,
    },
    "PollClose", Write, Authenticated, Some(AgentCapability::ChatWrite)
        => ()
}

request! {
    /// A poll's vote count per answer.
    #[derive(Debug)]
    PollResults {
        community: String,
        channel_id: String,
        poll_id: String,
    },
    "PollResults", Query, Authenticated, Some(AgentCapability::ChannelsHistory)
        => Vec<u32>
}

// What members wrote: bodies, names, tags, questions. A reaction is left out, since
// an emoji's length says which it is.
redacted!(
    ReactionAdd { community, channel_id, message_id; },
    ReactionRemove { community, channel_id, message_id; },
    ThreadCreate { community, channel_id, starter, auto_archive_seconds; name, forum_tag },
    ThreadSend { community, thread_id, also_to_channel, draft; body },
    CreateForumPost { community, channel_id; title, forum_tag, body },
    PollCreate { community, channel_id, message_id, multi_select, duration_seconds; question, answers },
);

domain! {
    /// A reactions, threads and polls request.
    RichRequest in Community::Rich {
        ReactionAdd,
        ReactionRemove,
        ThreadCreate,
        ThreadArchive,
        ThreadUnarchive,
        ThreadList,
        ThreadListActive,
        ThreadMessages,
        ThreadSend,
        CreateForumPost,
        PollCreate,
        PollVote,
        PollClose,
        PollResults,
    }
}
