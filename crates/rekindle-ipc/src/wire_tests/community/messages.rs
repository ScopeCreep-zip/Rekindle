use rekindle_types::search::{MessageSearch, SearchFilters, SearchSort};

use crate::protocol::{
    ChannelMessageRequest, ChannelRequest, PinRequest, RichRequest, UnreadRequest,
};
use crate::wire_tests::history_cursor;

pub(super) fn channel_request_samples() -> Vec<ChannelRequest> {
    requests!(ChannelRequest in community::channels {
        ChannelList { community: "community".into() },
        ChannelCreate {
            community: "community".into(),
            name: "name".into(),
            kind: "kind".into(),
            category: Some("option".into()),
            topic: Some("option".into()),
            slowmode_seconds: 3,
            parent_voice_channel: Some("option".into()),
        },
        ChannelDelete {
            community: "community".into(),
            channel_id: "channel-id".into(),
        },
        ChannelUpdate {
            community: "community".into(),
            channel_id: "channel-id".into(),
            name: Some("option".into()),
            topic: Some("option".into()),
            slowmode_seconds: Some(3),
        },
        ChannelRename {
            community: "community".into(),
            channel_id: "channel-id".into(),
            name: "name".into(),
        },
        ChannelMove {
            community: "community".into(),
            channel_id: "channel-id".into(),
            category: Some("option".into()),
        },
        ChannelReorder {
            community: "community".into(),
            channel_ids: vec!["one".into(), "two".into()],
        },
        ChannelSetTopic {
            community: "community".into(),
            channel_id: "channel-id".into(),
            topic: "topic".into(),
        },
        ChannelSetForumTags {
            community: "community".into(),
            channel_id: "channel-id".into(),
            forum_tags: vec!["one".into(), "two".into()],
        },
        ChannelSetSlowmode {
            community: "community".into(),
            channel_id: "channel-id".into(),
            seconds: 3,
        },
        ChannelOverwriteSet {
            community: "community".into(),
            channel_id: "channel-id".into(),
            target_type: "target-type".into(),
            target_id: "target-id".into(),
            allow: 7,
            deny: 7,
        },
        ChannelOverwriteDelete {
            community: "community".into(),
            channel_id: "channel-id".into(),
            target_type: "target-type".into(),
            target_id: "target-id".into(),
        },
        CategoryCreate {
            community: "community".into(),
            name: "name".into(),
        },
        CategoryDelete {
            community: "community".into(),
            category_id: "category-id".into(),
        },
        CategoryRename {
            community: "community".into(),
            category_id: "category-id".into(),
            name: "name".into(),
        },
        CategoryReorder {
            community: "community".into(),
            category_ids: vec!["one".into(), "two".into()],
        },
    })
}

pub(super) fn channel_message_request_samples() -> Vec<ChannelMessageRequest> {
    requests!(ChannelMessageRequest in community::messages {
        ChannelSend {
            community: "community".into(),
            channel: "channel".into(),
            body: "body".into(),
            reply_to: Some("option".into()),
            draft: Some(4),
        },
        ChannelMessageEdit {
            channel: "channel".into(),
            message_id: "message-id".into(),
            body: "body".into(),
        },
        ChannelMessageDelete {
            channel: "channel".into(),
            message_id: "message-id".into(),
        },
        ChannelMessageForward {
            source_community: "source-community".into(),
            source_channel: "source-channel".into(),
            source_message: "source-message".into(),
            dest_community: "dest-community".into(),
            dest_channel: "dest-channel".into(),
        },
        ChannelMessageAdminDelete {
            community: "community".into(),
            channel: "channel".into(),
            message_id: "message-id".into(),
            reason: Some("option".into()),
        },
        ChannelMessageBulkDelete {
            community: "community".into(),
            channel: "channel".into(),
            message_ids: vec!["one".into(), "two".into()],
            reason: Some("option".into()),
        },
        ChannelTyping {
            community: "community".into(),
            channel: "channel".into(),
            typing: true,
        },
        ChannelSetActive {
            community: "community".into(),
            channel: Some("option".into()),
            kind: "kind".into(),
        },
        ChannelMessages {
            channel: "channel".into(),
            limit: 3,
            before: Some(history_cursor()),
        },
        MekList { community: "community".into() },
        MekRotate {
            community: "community".into(),
            channel: "channel".into(),
        },
        MekRequest {
            community: "community".into(),
            channel: "channel".into(),
            generation: 7,
        },
    })
}

fn message_search() -> MessageSearch {
    MessageSearch {
        query: "message".into(),
        filters: SearchFilters::default(),
        sort: SearchSort::Relevance,
        limit: 25,
        offset: 0,
    }
}

pub(super) fn pin_request_samples() -> Vec<PinRequest> {
    requests!(PinRequest in community::pins {
        ChannelPins {
            community: "community".into(),
            channel_id: "channel-id".into(),
        },
        MessagePin {
            community: "community".into(),
            channel_id: "channel-id".into(),
            message_id: "message-id".into(),
        },
        MessageUnpin {
            community: "community".into(),
            channel_id: "channel-id".into(),
            message_id: "message-id".into(),
        },
        AttachmentPin {
            community: "community".into(),
            attachment_id: "attachment-id".into(),
            pinned: true,
        },
        AttachmentUpload {
            community: "community".into(),
            channel_id: "channel-id".into(),
            path: "path".into(),
        },
        AttachmentDownload {
            community: "community".into(),
            channel_id: "channel-id".into(),
            attachment_id: "attachment-id".into(),
            path: "path".into(),
        },
        AttachmentInfo {
            community: "community".into(),
            channel_id: "channel-id".into(),
            attachment_id: "attachment-id".into(),
        },
        VoiceMessageSend {
            community: "community".into(),
            channel_id: "channel-id".into(),
            pcm: vec![0, 1, 255],
        },
        VoiceMessageAudio {
            community: "community".into(),
            channel_id: "channel-id".into(),
            attachment_id: "attachment-id".into(),
        },
        MessageSearch {
            request: message_search(),
        },
    })
}

pub(super) fn rich_request_samples() -> Vec<RichRequest> {
    requests!(RichRequest in community::rich {
        ReactionAdd {
            community: "community".into(),
            channel_id: "channel-id".into(),
            message_id: "message-id".into(),
            emoji: "emoji".into(),
        },
        ReactionRemove {
            community: "community".into(),
            channel_id: "channel-id".into(),
            message_id: "message-id".into(),
            emoji: "emoji".into(),
        },
        ThreadCreate {
            community: "community".into(),
            channel_id: "channel-id".into(),
            name: Some("name".into()),
            starter: rekindle_types::read_position::MessageRef {
                author: "author".into(),
                message_id: "starter-message-id".into(),
            },
            forum_tag: Some("option".into()),
            auto_archive_seconds: Some(7),
        },
        ThreadArchive {
            community: "community".into(),
            thread_id: "thread-id".into(),
        },
        ThreadUnarchive {
            community: "community".into(),
            thread_id: "thread-id".into(),
        },
        ThreadList {
            community: "community".into(),
            channel_id: "channel-id".into(),
        },
        ThreadListActive {
            community: "community".into(),
            channel_id: "channel-id".into(),
        },
        ThreadMessages {
            community: "community".into(),
            thread_id: "thread-id".into(),
            limit: 3,
            before: Some(history_cursor()),
        },
        ThreadSend {
            community: "community".into(),
            thread_id: "thread-id".into(),
            body: "body".into(),
            also_to_channel: true,
            draft: Some(4),
        },
        CreateForumPost {
            community: "community".into(),
            channel_id: "channel-id".into(),
            title: "title".into(),
            forum_tag: Some("option".into()),
            body: "body".into(),
        },
        PollCreate {
            community: "community".into(),
            channel_id: "channel-id".into(),
            message_id: "message-id".into(),
            question: "question".into(),
            answers: vec!["one".into(), "two".into()],
            multi_select: true,
            duration_seconds: Some(7),
        },
        PollVote {
            community: "community".into(),
            channel_id: "channel-id".into(),
            poll_id: "poll-id".into(),
            selected_answers: vec![0, 1, 255],
        },
        PollClose {
            community: "community".into(),
            channel_id: "channel-id".into(),
            poll_id: "poll-id".into(),
        },
        PollResults {
            community: "community".into(),
            channel_id: "channel-id".into(),
            poll_id: "poll-id".into(),
        },
    })
}

pub(super) fn unread_request_samples() -> Vec<UnreadRequest> {
    requests!(UnreadRequest in community::unread {
        MembersOnScreen {
            community: "community".into(),
            members: vec!["one".into(), "two".into()],
        },
    })
}
