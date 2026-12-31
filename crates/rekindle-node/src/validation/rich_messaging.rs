//! The reaction, thread and poll requests' fields (plan E3.1 E3).

use rekindle_ipc::protocol::Refusal;
use rekindle_ipc::protocol::{community::rich, RichRequest};

use super::{channel, community, hex16, message_body, name, opt, page, pseudonym, text, Checked};

/// Longest message id a request names.
const MAX_MESSAGE_ID_LEN: usize = 128;
/// Longest expression a reaction carries.
const MAX_EXPRESSION_LEN: usize = 64;
/// Longest forum tag.
const MAX_FORUM_TAG_LEN: usize = 64;

pub(super) fn message_id(id: &str) -> Checked {
    if id.is_empty() {
        return Err(Refusal::new(400, "a message id is not empty"));
    }
    text(id, MAX_MESSAGE_ID_LEN, "message id")
}

fn refused(e: &rekindle_channel::error::ChannelError) -> Refusal {
    Refusal::new(400, e.to_string())
}

pub(super) fn check(request: &RichRequest) -> Checked {
    match request {
        RichRequest::ReactionAdd(rich::ReactionAdd {
            community: c,
            channel_id,
            message_id: m,
            emoji,
        })
        | RichRequest::ReactionRemove(rich::ReactionRemove {
            community: c,
            channel_id,
            message_id: m,
            emoji,
        }) => {
            community(c)?;
            channel(channel_id)?;
            message_id(m)?;
            text(emoji, MAX_EXPRESSION_LEN, "expression")
        }
        RichRequest::ThreadCreate(rich::ThreadCreate {
            community: c,
            channel_id,
            name: thread_name,
            starter,
            forum_tag,
            auto_archive_seconds,
        }) => {
            community(c)?;
            channel(channel_id)?;
            opt(thread_name.as_deref(), |title| name(title, "thread"))?;
            pseudonym(&starter.author, "author")?;
            message_id(&starter.message_id)?;
            opt(forum_tag.as_deref(), |tag| {
                text(tag, MAX_FORUM_TAG_LEN, "forum tag")
            })?;
            opt(auto_archive_seconds.as_ref(), |secs| {
                rekindle_channel::validate_auto_archive_seconds(*secs)
                    .map(drop)
                    .map_err(|e| refused(&e))
            })
        }
        RichRequest::ThreadArchive(rich::ThreadArchive {
            community: c,
            thread_id,
        })
        | RichRequest::ThreadUnarchive(rich::ThreadUnarchive {
            community: c,
            thread_id,
        }) => {
            community(c)?;
            hex16(thread_id, "thread id")
        }
        RichRequest::ThreadList(rich::ThreadList {
            community: c,
            channel_id,
        })
        | RichRequest::ThreadListActive(rich::ThreadListActive {
            community: c,
            channel_id,
        }) => {
            community(c)?;
            channel(channel_id)
        }
        RichRequest::ThreadMessages(rich::ThreadMessages {
            community: c,
            thread_id,
            limit,
            ..
        }) => {
            community(c)?;
            hex16(thread_id, "thread id")?;
            page(*limit)
        }
        RichRequest::ThreadSend(rich::ThreadSend {
            community: c,
            thread_id,
            body,
            also_to_channel: _,
            draft: _,
        }) => {
            community(c)?;
            hex16(thread_id, "thread id")?;
            message_body(body)
        }
        RichRequest::CreateForumPost(rich::CreateForumPost {
            community: c,
            channel_id,
            title,
            forum_tag,
            body,
        }) => {
            community(c)?;
            channel(channel_id)?;
            name(title, "forum post title")?;
            opt(forum_tag.as_deref(), |tag| {
                text(tag, MAX_FORUM_TAG_LEN, "forum tag")
            })?;
            message_body(body)
        }
        RichRequest::PollCreate(rich::PollCreate {
            community: c,
            channel_id,
            message_id: m,
            question,
            answers,
            ..
        }) => {
            community(c)?;
            channel(channel_id)?;
            message_id(m)?;
            rekindle_channel::validate_poll_create(question, answers).map_err(|e| refused(&e))
        }
        RichRequest::PollVote(rich::PollVote {
            community: c,
            channel_id,
            poll_id,
            selected_answers,
        }) => {
            community(c)?;
            channel(channel_id)?;
            hex16(poll_id, "poll id")?;
            if selected_answers.is_empty() {
                return Err(Refusal::new(400, "a vote selects at least one answer"));
            }
            Ok(())
        }
        RichRequest::PollClose(rich::PollClose {
            community: c,
            channel_id,
            poll_id,
        })
        | RichRequest::PollResults(rich::PollResults {
            community: c,
            channel_id,
            poll_id,
        }) => {
            community(c)?;
            channel(channel_id)?;
            hex16(poll_id, "poll id")
        }
    }
}
