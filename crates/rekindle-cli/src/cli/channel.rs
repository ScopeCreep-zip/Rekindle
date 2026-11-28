//! Channel and voice CLI types.
//!
//! Community, channel, and message are `--flag` arguments that accept
//! double-quoted string inputs. This handles spaces, special characters,
//! and multi-word names cleanly without positional parsing ambiguity.

use clap::Subcommand;

/// Channel operation subcommands.
#[derive(Subcommand)]
pub enum ChannelCmd {
    /// List channels in a community (grouped by category).
    List {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
    },

    /// Create a channel.
    Create {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name.
        #[arg(long, short = 'n')]
        name: String,
        /// Channel kind: text, voice, announcement, forum.
        #[arg(long, default_value = "text")]
        kind: String,
        /// Category ID to place the channel in.
        #[arg(long)]
        category: Option<String>,
        /// Channel topic.
        #[arg(long)]
        topic: Option<String>,
        /// Slowmode cooldown in seconds (0 = disabled).
        #[arg(long)]
        slowmode: Option<u32>,
    },

    /// Delete a channel.
    Delete {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
    },

    /// Update a channel's properties.
    Update {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// New name.
        #[arg(long)]
        name: Option<String>,
        /// New topic.
        #[arg(long)]
        topic: Option<String>,
        /// New slowmode cooldown in seconds.
        #[arg(long)]
        slowmode: Option<u32>,
    },

    /// Send a message to a channel.
    ///
    /// Example: rekindle channel send -c "my community" -C "general" -m "hello world"
    Send {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// Message body.
        #[arg(long, short = 'm')]
        message: String,
        /// Reply to a specific message ID.
        #[arg(long)]
        reply_to: Option<String>,
    },

    /// Open a forum post: a thread in a forum channel and its starter, one
    /// outcome (plan E3.3, FT1).
    ///
    /// Example: rekindle channel forum-post -c "my community" -C ideas -t "Maps" -m "post yours"
    ForumPost {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Forum channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// The post's title.
        #[arg(long, short = 't')]
        title: String,
        /// The starter message.
        #[arg(long, short = 'm')]
        message: String,
        /// One of the forum's tags.
        #[arg(long)]
        tag: Option<String>,
    },

    /// Edit one of our messages (plan E3.3 E1: only its author edits; the
    /// latest edit wins).
    ///
    /// Example: rekindle channel edit-message -c "my community" -C general -i <ID> -m "fixed"
    EditMessage {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// Message ID.
        #[arg(long, short = 'i')]
        msg_id: String,
        /// The new body.
        #[arg(long, short = 'm')]
        message: String,
    },

    /// Delete one of our messages for members (plan E3.3 E3, E4).
    DeleteMessage {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// Message ID.
        #[arg(long, short = 'i')]
        msg_id: String,
    },

    /// Remove another member's message as a moderator (`MANAGE_MESSAGES`;
    /// plan E3.3 M1–M4: the host refuses a post whose author outranks us).
    RemoveMessage {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// Message ID.
        #[arg(long, short = 'i')]
        msg_id: String,
        /// The reason sent with the removal.
        #[arg(long)]
        reason: Option<String>,
    },

    /// Read channel message history.
    History {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// Maximum number of messages.
        #[arg(long, default_value = "50")]
        limit: usize,
        /// Load messages before this message ID.
        #[arg(long)]
        before: Option<String>,
        /// Messages since timestamp (ISO 8601 or epoch ms).
        #[arg(long)]
        since: Option<String>,
    },

    /// Live-stream channel messages (gossip + DHT watch).
    Watch {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
    },

    /// Pin a message.
    Pin {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// Message ID.
        #[arg(long, short = 'i')]
        msg_id: String,
    },

    /// Unpin a message.
    Unpin {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// Message ID.
        #[arg(long, short = 'i')]
        msg_id: String,
    },
}

/// Voice channel operation subcommands.
#[derive(Subcommand)]
pub enum VoiceCmd {
    /// Join a voice channel (MEK derive, session establish).
    Join {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Voice channel name or ID.
        #[arg(long, short = 'C')]
        channel: String,
        /// Join muted.
        #[arg(long)]
        muted: bool,
        /// Join deafened.
        #[arg(long)]
        deafened: bool,
        /// Stay joined and stream the channel's voice events until Ctrl-C,
        /// then leave.
        #[arg(long)]
        watch: bool,
    },

    /// Leave current voice session.
    Leave,

    /// Show the current voice session and audio endpoints.
    Status,

    /// List audio inputs and outputs on the Host.
    Devices,

    /// Set audio device IDs. An omitted ID selects the system default.
    SetDevices {
        #[arg(long)]
        input: Option<String>,
        #[arg(long)]
        output: Option<String>,
    },

    /// Set microphone mute (default on).
    Mute {
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        muted: bool,
    },

    /// Set playback deafen (default on).
    Deafen {
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        deafened: bool,
    },
}

/// A community's channel administration (`rekindle community channel …`).
#[derive(Subcommand)]
pub enum CommunityChannelCmd {
    /// A channel's permission overwrites for @everyone, a role or a member.
    #[command(subcommand)]
    Overwrite(OverwriteCmd),
}

/// Channel permission overwrite subcommands (the host reviews each as a
/// consequential governance write, `SetChannelOverwrite` /
/// `DeleteChannelOverwrite`; `--yes` commits it without a terminal).
#[derive(Subcommand)]
pub enum OverwriteCmd {
    /// Set a channel's overwrite for one target.
    ///
    /// Example: rekindle community channel overwrite set -c <ANCHOR> -C <CHANNEL_ID>
    /// --target role:<ROLE_ID> --deny 0x800
    Set {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel ID (32 hex characters).
        #[arg(long, short = 'C')]
        channel: String,
        /// `everyone`, `role:<role id>` or `member:<pseudonym>`.
        #[arg(long)]
        target: String,
        /// Permissions to allow: a bitmask, decimal or 0x hex; repeatable.
        #[arg(long)]
        allow: Vec<String>,
        /// Permissions to deny: a bitmask, decimal or 0x hex; repeatable.
        #[arg(long)]
        deny: Vec<String>,
    },

    /// Clear a channel's overwrite for one target.
    Delete {
        /// Community name or anchor key.
        #[arg(long, short = 'c')]
        community: String,
        /// Channel ID (32 hex characters).
        #[arg(long, short = 'C')]
        channel: String,
        /// `everyone`, `role:<role id>` or `member:<pseudonym>`.
        #[arg(long)]
        target: String,
    },
}
