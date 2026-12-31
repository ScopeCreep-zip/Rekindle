//! The channels and categories: their list, creation, edits, order and overwrites (plan E3.1), carried as `CommunityRequest::Channels`.

use rekindle_types::display::ChannelOverviewDisplay;
use rekindle_types::dto::community_acts::{CategoryMade, ChannelMade, EntryWritten};

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// List channels in a community.
    #[derive(Debug)]
    ChannelList { community: String },
    "ChannelList", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<ChannelOverviewDisplay>
}

request! {
    /// Create a new channel in a community.
    ChannelCreate {
        community: String,
        name: String,
        kind: String,
        category: Option<String>,
        topic: Option<String>,
        slowmode_seconds: u32,
        /// The voice channel a text-in-voice channel belongs to.
        parent_voice_channel: Option<String>,
    },
    "ChannelCreate", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ChannelMade
}

request! {
    /// Delete a channel.
    #[derive(Debug)]
    ChannelDelete {
        community: String,
        channel_id: String,
    },
    "ChannelDelete", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => EntryWritten
}

request! {
    /// Update channel properties.
    ChannelUpdate {
        community: String,
        channel_id: String,
        name: Option<String>,
        topic: Option<String>,
        slowmode_seconds: Option<u32>,
    },
    "ChannelUpdate", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => EntryWritten
}

request! {
    /// Rename a channel.
    ChannelRename {
        community: String,
        channel_id: String,
        name: String,
    },
    "ChannelRename", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Move a channel into a category, or out of every category (`None`).
    #[derive(Debug)]
    ChannelMove {
        community: String,
        channel_id: String,
        category: Option<String>,
    },
    "ChannelMove", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Order a community's channels: each gets its index as its position.
    #[derive(Debug)]
    ChannelReorder {
        community: String,
        channel_ids: Vec<String>,
    },
    "ChannelReorder", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Set a channel's topic.
    ChannelSetTopic {
        community: String,
        channel_id: String,
        topic: String,
    },
    "ChannelSetTopic", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Set a forum channel's tags.
    ChannelSetForumTags {
        community: String,
        channel_id: String,
        forum_tags: Vec<String>,
    },
    "ChannelSetForumTags", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Set a channel's slowmode: the seconds a member waits between posts
    /// (0 turns it off).
    #[derive(Debug)]
    ChannelSetSlowmode {
        community: String,
        channel_id: String,
        seconds: u32,
    },
    "ChannelSetSlowmode", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Set a channel's permission overwrite for a role or member.
    #[derive(Debug)]
    ChannelOverwriteSet {
        community: String,
        channel_id: String,
        target_type: String,
        target_id: String,
        allow: u64,
        deny: u64,
    },
    "ChannelOverwriteSet", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Clear a channel's permission overwrite for a role or member.
    #[derive(Debug)]
    ChannelOverwriteDelete {
        community: String,
        channel_id: String,
        target_type: String,
        target_id: String,
    },
    "ChannelOverwriteDelete", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Create a channel category.
    CategoryCreate { community: String, name: String },
    "CategoryCreate", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => CategoryMade
}

request! {
    /// Delete a channel category; its channels leave it.
    #[derive(Debug)]
    CategoryDelete {
        community: String,
        category_id: String,
    },
    "CategoryDelete", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Rename a channel category.
    CategoryRename {
        community: String,
        category_id: String,
        name: String,
    },
    "CategoryRename", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Order a community's categories: each gets its index as its position.
    #[derive(Debug)]
    CategoryReorder {
        community: String,
        category_ids: Vec<String>,
    },
    "CategoryReorder", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

// A channel's name, topic and tags are its members' own words.
redacted!(
    ChannelCreate { community, kind, category, slowmode_seconds, parent_voice_channel; name, topic },
    ChannelUpdate { community, channel_id, slowmode_seconds; name, topic },
    ChannelRename { community, channel_id; name },
    ChannelSetTopic { community, channel_id; topic },
    ChannelSetForumTags { community, channel_id; forum_tags },
    CategoryCreate { community; name },
    CategoryRename { community, category_id; name },
);

domain! {
    /// A channels and categories request.
    ChannelRequest in Community::Channels {
        ChannelList,
        ChannelCreate,
        ChannelDelete,
        ChannelUpdate,
        ChannelRename,
        ChannelMove,
        ChannelReorder,
        ChannelSetTopic,
        ChannelSetForumTags,
        ChannelSetSlowmode,
        ChannelOverwriteSet,
        ChannelOverwriteDelete,
        CategoryCreate,
        CategoryDelete,
        CategoryRename,
        CategoryReorder,
    }
}
