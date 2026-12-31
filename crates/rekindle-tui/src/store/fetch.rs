//! What the store asks the Host for, and what comes back. Each need is one
//! request; the store says when it has one and never waits.

use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::{
    dm, friend, group_dm, identity, node, ChannelMessageRequest, CommunityRequest,
    FollowingRequest, IpcRequest, LifecycleRequest, ReadingRequest, RichRequest, SessionEntry,
    WorkspaceRequest,
};
use rekindle_types::activity::ActivityListItem;
use rekindle_types::display::StatusSnapshot;
use rekindle_types::dto::channel_message::ChannelMessageView;
use rekindle_types::dto::community::{CommunityMemberView, CommunityView};
use rekindle_types::dto::friends::{Friend, PendingRequest};
use rekindle_types::dto::group_dm::GroupDmView;
use rekindle_types::dto::identity::IdentityShown;
use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use rekindle_types::subscription_events::{ConversationRef, UnreadIn};
use rekindle_types::thread::{FollowedThread, ThreadInfo};

use super::conversation::PAGE;
use super::message::Message;

/// How many entries of the activity feed one request asks for.
const ACTIVITY: u16 = 20;

/// Something the store wants to know.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Need {
    /// Who we are.
    Me,
    Communities,
    Members(String),
    /// The threads of a channel.
    Threads {
        community: String,
        channel: String,
    },
    Friends,
    Requests,
    Groups,
    Sessions,
    Unread,
    /// The threads we follow, before this one.
    Followed(Option<HistoryCursor>),
    /// What happened, before this entry.
    Activity(Option<i64>),
    /// How the node and its routes stand; later changes come as events.
    Status,
    /// How strong the network is, 0 to 5.
    Bars,
    /// A page of a conversation, before this place or the newest.
    Page(ConversationRef, Option<HistoryCursor>),
}

/// The answer to a [`Need`].
#[derive(Debug)]
pub enum Arrived {
    Me(Option<IdentityShown>),
    Communities(Vec<CommunityView>),
    Members(String, Vec<CommunityMemberView>),
    /// Some threads of a community.
    Threads(String, Vec<ThreadInfo>),
    Friends(Vec<Friend>),
    Requests(Vec<PendingRequest>),
    Groups(Vec<GroupDmView>),
    Sessions(Vec<SessionEntry>),
    Unread(Vec<UnreadIn>),
    Followed {
        older: bool,
        page: HistoryPage<FollowedThread>,
    },
    Activity(Vec<ActivityListItem>),
    Status(Box<StatusSnapshot>),
    Bars(u8),
    Page(ConversationRef, HistoryPage<Message>),
}

/// A request about a community as a whole: what it is, who is in it, and
/// coming and going.
#[must_use]
pub const fn lifecycle(request: LifecycleRequest) -> IpcRequest {
    IpcRequest::Community(CommunityRequest::Lifecycle(request))
}

/// Ask for `need`.
///
/// # Errors
/// The Host refused, or did not answer.
pub async fn fetch(client: &DaemonClient, need: Need) -> Result<Arrived, ClientError> {
    Ok(match need {
        Need::Me => Arrived::Me(client.ask(identity::Show).await?),
        Need::Communities => Arrived::Communities(
            client
                .ask_as(lifecycle(LifecycleRequest::CommunityViews))
                .await?,
        ),
        Need::Members(community) => {
            let request = LifecycleRequest::CommunityMembers {
                anchor: community.clone(),
            };
            Arrived::Members(community, client.ask_as(lifecycle(request)).await?)
        }
        Need::Threads { community, channel } => {
            let request = RichRequest::ThreadList {
                community: community.clone(),
                channel_id: channel,
            };
            let request = IpcRequest::Community(CommunityRequest::Rich(request));
            Arrived::Threads(community, client.ask_as(request).await?)
        }
        Need::Friends => Arrived::Friends(client.ask(friend::List).await?),
        Need::Requests => Arrived::Requests(client.ask(friend::Requests).await?),
        Need::Groups => Arrived::Groups(client.ask(group_dm::List).await?),
        Need::Sessions => {
            let request = IpcRequest::Workspace(WorkspaceRequest::List);
            Arrived::Sessions(client.ask_as(request).await?)
        }
        Need::Unread => {
            let request = IpcRequest::Reading(ReadingRequest::UnreadList);
            Arrived::Unread(client.ask_as(request).await?)
        }
        Need::Followed(before) => {
            let older = before.is_some();
            let request = FollowingRequest::ThreadsFollowed {
                limit: PAGE,
                before,
            };
            Arrived::Followed {
                older,
                page: client.ask_as(IpcRequest::Following(request)).await?,
            }
        }
        Need::Activity(before) => {
            let request = IpcRequest::ActivityList {
                before,
                limit: ACTIVITY,
            };
            Arrived::Activity(client.ask_as(request).await?)
        }
        Need::Status => Arrived::Status(Box::new(client.ask(node::Status).await?)),
        Need::Bars => {
            /// The one field of the answer that is shown.
            #[derive(serde::Deserialize)]
            struct Strength {
                bars: u8,
            }
            let Strength { bars } = client.ask_as(IpcRequest::NetworkStatus).await?;
            Arrived::Bars(bars)
        }
        Need::Page(conversation, before) => {
            let page = page(client, &conversation, before).await?;
            Arrived::Page(conversation, page)
        }
    })
}

async fn page(
    client: &DaemonClient,
    conversation: &ConversationRef,
    before: Option<HistoryCursor>,
) -> Result<HistoryPage<Message>, ClientError> {
    let limit = PAGE;
    match conversation.clone() {
        ConversationRef::Channel { channel, .. } => {
            let request = ChannelMessageRequest::ChannelMessages {
                channel,
                limit,
                before,
            };
            let request = IpcRequest::Community(CommunityRequest::Messages(request));
            client.ask_as(request).await.map(rows::<ChannelMessageView>)
        }
        ConversationRef::Thread { community, thread } => {
            let request = RichRequest::ThreadMessages {
                community,
                thread_id: thread,
                limit,
                before,
            };
            let request = IpcRequest::Community(CommunityRequest::Rich(request));
            client.ask_as(request).await.map(rows::<ChannelMessageView>)
        }
        ConversationRef::Dm { peer_key } => {
            let request = dm::History {
                peer_key,
                limit,
                before,
            };
            client.ask(request).await.map(rows)
        }
        ConversationRef::GroupDm { group_id } => {
            let request = group_dm::Messages {
                group_id,
                limit,
                before,
            };
            client.ask(request).await.map(rows)
        }
    }
}

fn rows<T: Into<Message>>(page: HistoryPage<T>) -> HistoryPage<Message> {
    match page {
        HistoryPage::Messages { epoch, messages } => HistoryPage::Messages {
            epoch,
            messages: messages.into_iter().map(Into::into).collect(),
        },
        HistoryPage::Reset => HistoryPage::Reset,
    }
}
