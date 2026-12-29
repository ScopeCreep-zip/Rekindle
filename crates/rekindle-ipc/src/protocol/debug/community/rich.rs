//! `Debug` for the reaction, thread and poll requests: bodies, names,
//! questions and answers are what members wrote, so only their sizes are
//! logged.

use crate::protocol::RichRequest;

impl std::fmt::Debug for RichRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReactionAdd {
                community,
                channel_id,
                message_id,
                ..
            }
            | Self::ReactionRemove {
                community,
                channel_id,
                message_id,
                ..
            } => f
                .debug_struct(self.name())
                .field("community", community)
                .field("channel_id", channel_id)
                .field("message_id", message_id)
                .finish_non_exhaustive(),
            Self::ThreadCreate {
                community,
                channel_id,
                name,
                starter,
                auto_archive_seconds,
                ..
            } => f
                .debug_struct("ThreadCreate")
                .field("community", community)
                .field("channel_id", channel_id)
                .field("name_len", &name.as_ref().map(String::len))
                .field("starter", starter)
                .field("auto_archive_seconds", auto_archive_seconds)
                .finish_non_exhaustive(),
            Self::ThreadArchive {
                community,
                thread_id,
            }
            | Self::ThreadUnarchive {
                community,
                thread_id,
            } => f
                .debug_struct(self.name())
                .field("community", community)
                .field("thread_id", thread_id)
                .finish(),
            Self::ThreadList {
                community,
                channel_id,
            }
            | Self::ThreadListActive {
                community,
                channel_id,
            } => f
                .debug_struct(self.name())
                .field("community", community)
                .field("channel_id", channel_id)
                .finish(),
            Self::ThreadMessages {
                community,
                thread_id,
                limit,
                before,
            } => f
                .debug_struct("ThreadMessages")
                .field("community", community)
                .field("thread_id", thread_id)
                .field("limit", limit)
                .field("older", &before.is_some())
                .finish(),
            Self::ThreadSend {
                community,
                thread_id,
                body,
                also_to_channel,
                draft,
            } => f
                .debug_struct("ThreadSend")
                .field("community", community)
                .field("thread_id", thread_id)
                .field("body_len", &body.len())
                .field("also_to_channel", also_to_channel)
                .field("draft", draft)
                .finish(),
            Self::CreateForumPost {
                community,
                channel_id,
                title,
                forum_tag,
                body,
            } => f
                .debug_struct("CreateForumPost")
                .field("community", community)
                .field("channel_id", channel_id)
                .field("title_len", &title.len())
                .field("forum_tag_len", &forum_tag.as_ref().map(String::len))
                .field("body_len", &body.len())
                .finish(),
            Self::PollCreate {
                community,
                channel_id,
                message_id,
                answers,
                multi_select,
                duration_seconds,
                ..
            } => f
                .debug_struct("PollCreate")
                .field("community", community)
                .field("channel_id", channel_id)
                .field("message_id", message_id)
                .field("answers", &answers.len())
                .field("multi_select", multi_select)
                .field("duration_seconds", duration_seconds)
                .finish_non_exhaustive(),
            Self::PollVote {
                community,
                channel_id,
                poll_id,
                selected_answers,
            } => f
                .debug_struct("PollVote")
                .field("community", community)
                .field("channel_id", channel_id)
                .field("poll_id", poll_id)
                .field("selected_answers", selected_answers)
                .finish(),
            Self::PollClose {
                community,
                channel_id,
                poll_id,
            }
            | Self::PollResults {
                community,
                channel_id,
                poll_id,
            } => f
                .debug_struct(self.name())
                .field("community", community)
                .field("channel_id", channel_id)
                .field("poll_id", poll_id)
                .finish(),
        }
    }
}
