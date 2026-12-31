//! Reactions, threads, forum posts and polls (plan E3.1 E3), answered by the
//! Host's channel adapter on both modes.

use rekindle_channel::{ForumPost, NewThread, NewThreadReply};
use rekindle_ipc::protocol::community::rich::{
    CreateForumPost, PollClose, PollCreate, PollResults, PollVote, ReactionAdd, ReactionRemove,
    ThreadArchive, ThreadCreate, ThreadList, ThreadListActive, ThreadMessages, ThreadSend,
    ThreadUnarchive,
};
use rekindle_ipc::protocol::{Answer, Handle};
use rekindle_types::governance::ThreadStarter;
use rekindle_types::id::PseudonymKey;

use super::Communities;
use crate::host::adapters::channel::refusal;
use crate::host::adapters::channel::rich::NewPoll;

impl Handle<ReactionAdd> for Communities<'_> {
    async fn handle(&self, r: ReactionAdd) -> Answer<ReactionAdd> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .react(&community, &r.channel_id, &r.message_id, &r.emoji, true)
            .await
            .map_err(|e| refusal(&e, "reaction add"))
    }
}

impl Handle<ReactionRemove> for Communities<'_> {
    async fn handle(&self, r: ReactionRemove) -> Answer<ReactionRemove> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .react(&community, &r.channel_id, &r.message_id, &r.emoji, false)
            .await
            .map_err(|e| refusal(&e, "reaction remove"))
    }
}

impl Handle<ThreadCreate> for Communities<'_> {
    async fn handle(&self, r: ThreadCreate) -> Answer<ThreadCreate> {
        let community = self.anchor(&r.community)?;
        let thread = NewThread {
            channel_id: &r.channel_id,
            name: r.name.as_deref(),
            starter: ThreadStarter {
                author: PseudonymKey::from_hex_lossy(&r.starter.author),
                message_id: r.starter.message_id,
            },
            forum_tag: r.forum_tag,
            auto_archive_seconds: r.auto_archive_seconds,
        };
        self.channel()
            .create_thread(&community, thread)
            .await
            .map_err(|e| refusal(&e, "thread create"))
    }
}

impl Handle<ThreadArchive> for Communities<'_> {
    async fn handle(&self, r: ThreadArchive) -> Answer<ThreadArchive> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .archive_thread(&community, &r.thread_id)
            .await
            .map_err(|e| refusal(&e, "thread archive"))
    }
}

impl Handle<ThreadUnarchive> for Communities<'_> {
    async fn handle(&self, r: ThreadUnarchive) -> Answer<ThreadUnarchive> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .unarchive_thread(&community, &r.thread_id)
            .await
            .map_err(|e| refusal(&e, "thread unarchive"))
    }
}

impl Handle<ThreadList> for Communities<'_> {
    async fn handle(&self, r: ThreadList) -> Answer<ThreadList> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .threads(&community, &r.channel_id, false)
            .await
            .map_err(|e| refusal(&e, "thread list"))
    }
}

impl Handle<ThreadListActive> for Communities<'_> {
    async fn handle(&self, r: ThreadListActive) -> Answer<ThreadListActive> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .threads(&community, &r.channel_id, true)
            .await
            .map_err(|e| refusal(&e, "active threads"))
    }
}

impl Handle<ThreadMessages> for Communities<'_> {
    async fn handle(&self, r: ThreadMessages) -> Answer<ThreadMessages> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .thread_messages(&community, &r.thread_id, r.limit, r.before)
            .await
            .map_err(|e| refusal(&e, "thread messages"))
    }
}

impl Handle<ThreadSend> for Communities<'_> {
    async fn handle(&self, r: ThreadSend) -> Answer<ThreadSend> {
        let community = self.anchor(&r.community)?;
        let reply = NewThreadReply {
            thread_id: &r.thread_id,
            body: &r.body,
            also_to_channel: r.also_to_channel,
        };
        self.channel()
            .send_thread_message(&community, reply, r.draft)
            .await
            .map_err(|e| refusal(&e, "thread send"))
    }
}

impl Handle<CreateForumPost> for Communities<'_> {
    async fn handle(&self, r: CreateForumPost) -> Answer<CreateForumPost> {
        let community = self.anchor(&r.community)?;
        let post = ForumPost {
            channel_id: &r.channel_id,
            title: &r.title,
            forum_tag: r.forum_tag,
            body: &r.body,
        };
        self.channel()
            .create_forum_post(&community, post)
            .await
            .map_err(|e| refusal(&e, "forum post"))
    }
}

impl Handle<PollCreate> for Communities<'_> {
    async fn handle(&self, r: PollCreate) -> Answer<PollCreate> {
        let community = self.anchor(&r.community)?;
        let poll = NewPoll {
            channel_id: &r.channel_id,
            message_id: &r.message_id,
            question: &r.question,
            answers: r.answers,
            multi_select: r.multi_select,
            duration_seconds: r.duration_seconds,
        };
        self.channel()
            .create_poll(&community, poll)
            .await
            .map_err(|e| refusal(&e, "poll create"))
    }
}

impl Handle<PollVote> for Communities<'_> {
    async fn handle(&self, r: PollVote) -> Answer<PollVote> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .vote_poll(&community, &r.channel_id, &r.poll_id, r.selected_answers)
            .await
            .map_err(|e| refusal(&e, "poll vote"))
    }
}

impl Handle<PollClose> for Communities<'_> {
    async fn handle(&self, r: PollClose) -> Answer<PollClose> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .close_poll(&community, &r.channel_id, &r.poll_id)
            .await
            .map_err(|e| refusal(&e, "poll close"))
    }
}

impl Handle<PollResults> for Communities<'_> {
    async fn handle(&self, r: PollResults) -> Answer<PollResults> {
        let community = self.anchor(&r.community)?;
        self.channel()
            .poll_results(&community, &r.channel_id, &r.poll_id)
            .await
            .map_err(|e| refusal(&e, "poll results"))
    }
}
