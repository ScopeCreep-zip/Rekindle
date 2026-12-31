//! Group DM subcommands (plan E2.6).

use clap::Subcommand;
use rekindle_types::history_place::HistoryCursor;

/// Group DMs: 3-8 members, no governance.
#[derive(Subcommand)]
pub enum GroupDmCmd {
    /// Start, answer or follow a verified group call.
    #[command(subcommand)]
    Call(GroupCallCmd),
    /// Create a group of you and 2-7 friends.
    Create {
        /// The group's name.
        #[arg(long, short = 'n')]
        name: String,
        /// A friend's display name, nickname or public key (repeat for each,
        /// 2-7).
        #[arg(long = "member", short = 'm', required = true)]
        members: Vec<String>,
        /// The member whose chat it comes from (its attached room): display
        /// name, nickname or public key.
        #[arg(long = "from")]
        origin_peer: Option<String>,
    },
    /// Accept a pending invite.
    Accept {
        /// The group id (32 hex).
        group_id: String,
    },
    /// Decline a pending invite.
    Decline {
        /// The group id (32 hex).
        group_id: String,
    },
    /// Leave a group; every other member rotates its key.
    Leave {
        /// The group id (32 hex).
        group_id: String,
    },
    /// Rename a group we created; every member sees the new name.
    Rename {
        /// The group id (32 hex).
        group_id: String,
        /// The new name.
        name: String,
    },
    /// Invite friends into a group we created (at most eight in all);
    /// each accepts or declines.
    Invite {
        /// The group id (32 hex).
        group_id: String,
        /// Each friend's display name, nickname or public key.
        #[arg(required = true)]
        members: Vec<String>,
    },
    /// Send a message to a group.
    Send {
        /// The group id (32 hex).
        group_id: String,
        /// The message text.
        text: String,
        /// The client id (a UUID) of the group message this one replies to.
        #[arg(long, value_parser = parse_client_id)]
        reply_to: Option<String>,
    },
    /// Your groups and pending invites.
    List,
    /// A group's stored messages, oldest first.
    Messages {
        /// The group id (32 hex).
        group_id: String,
        /// Max messages.
        #[arg(long, default_value = "50")]
        limit: u32,
        /// Read the page before one already read: its `older` value.
        #[arg(long, value_parser = crate::history_page::parse_cursor)]
        before: Option<HistoryCursor>,
    },
}

#[derive(Subcommand)]
pub enum GroupCallCmd {
    /// Ring selected members of a held group.
    Start {
        group_id: String,
        #[arg(long = "member", short = 'm', required = true)]
        members: Vec<String>,
        #[arg(long)]
        video: bool,
    },
    /// Join an incoming group call.
    Join { call_id: String },
    /// Decline an incoming group call.
    Decline { call_id: String },
    /// End or leave a group call.
    End { call_id: String },
    /// Temporarily mute a caller.
    Mute {
        caller: String,
        #[arg(long, default_value = "300")]
        seconds: u32,
    },
    /// Show the caller's group ring status.
    Status { call_id: String },
    /// Follow a group call until interrupted.
    Watch { call_id: String },
}

/// A message's client id, checked as the Host checks it
/// (`rekindle-node` `validation::friends::client_id`): a 36-character UUID.
fn parse_client_id(s: &str) -> Result<String, String> {
    if s.len() == 36 && uuid::Uuid::parse_str(s).is_ok() {
        Ok(s.to_owned())
    } else {
        Err("want a message client id (a UUID)".into())
    }
}
