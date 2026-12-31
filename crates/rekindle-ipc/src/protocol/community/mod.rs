//! The community-domain requests (plan E3.1), carried as
//! `IpcRequest::Community`: one sub-enum per domain, each in its own file.
//! Every leaf keeps its own name: `IpcRequest::name` answers the leaf, so
//! the intent table, the lanes and the audit log name it as before.

pub mod activities;
pub mod audit;
pub mod channels;
pub mod expressions;
pub mod lifecycle;
pub mod members;
pub mod messages;
pub mod pins;
pub mod rich;
pub mod settings;
pub mod unread;

pub use activities::ActivityRequest;
pub use audit::AuditRequest;
pub use channels::ChannelRequest;
pub use expressions::ExpressionRequest;
pub use lifecycle::LifecycleRequest;
pub use members::MemberRequest;
pub use messages::ChannelMessageRequest;
pub use pins::PinRequest;
pub use rich::RichRequest;
pub use settings::SettingsRequest;
pub use unread::UnreadRequest;

use serde::{Deserialize, Serialize};

use crate::message::SecurityLevel;
use crate::protocol::{AgentCapability, Lane};

/// Declare [`CommunityRequest`]: its domains, and every fact about a request
/// read from the domain that holds it.
macro_rules! community_domains {
    ($($(#[$meta:meta])* $domain:ident($request:ident)),+ $(,)?) => {
        /// A community-domain request: one variant per domain.
        #[derive(Clone, Serialize, Deserialize)]
        pub enum CommunityRequest {
            $($(#[$meta])* $domain($request)),+
        }

        impl CommunityRequest {
            /// The leaf's name, without its fields.
            #[must_use]
            pub fn name(&self) -> &'static str {
                self.class().0
            }

            /// The lane the request runs in.
            #[must_use]
            pub fn lane(&self) -> Lane {
                self.class().1
            }

            pub(crate) fn class(&self) -> (&'static str, Lane, SecurityLevel) {
                match self {
                    $(Self::$domain(request) => request.class()),+
                }
            }

            /// The capability an `Agent`-level sender needs for this
            /// request, or `None` when no agent may send it.
            #[must_use]
            pub fn agent_capability(&self) -> Option<AgentCapability> {
                match self {
                    $(Self::$domain(request) => request.agent_capability()),+
                }
            }
        }

        impl std::fmt::Debug for CommunityRequest {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    $(Self::$domain(request) => std::fmt::Debug::fmt(request, f)),+
                }
            }
        }
    };
}

community_domains! {
    /// Communities: create, join, leave, the lists, the waiting room, ownership and invites.
    Lifecycle(LifecycleRequest),
    /// Community settings: our per-community profile and pictures, the policy, onboarding and the welcome screen.
    Settings(SettingsRequest),
    /// Channels and categories: their list, creation, edits, order and overwrites.
    Channels(ChannelRequest),
    /// Channel messages: sending, editing, deleting, forwarding, history, typing, the active channel and the channel keys.
    Messages(ChannelMessageRequest),
    /// The members on screen.
    Unread(UnreadRequest),
    /// Audit log and the default notification level.
    Audit(AuditRequest),
    /// Community activities: scheduled events, their RSVPs and the game servers.
    Activities(ActivityRequest),
    /// Member management: roles and their assignment, kicks, bans, timeouts, member blocks, automod and mod reports.
    Members(MemberRequest),
    /// Pins and search.
    Pins(PinRequest),
    /// Reactions, threads and polls.
    Rich(RichRequest),
    /// Custom emoji and stickers.
    Expressions(ExpressionRequest),
}
