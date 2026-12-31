//! The general channel's history as a node of a [`Community`] reads it.

use std::time::Duration;

use rekindle_ipc::protocol::{
    community::channels, community::messages, ChannelMessageRequest, ChannelRequest,
    CommunityRequest, IpcRequest,
};

use crate::community::Community;
use crate::harness::{eventually, Refused};

impl Community {
    /// The general channel's id as node `i` lists it.
    pub async fn general_id(&self, i: usize) -> String {
        let channels = self.nodes[i]
            .call(IpcRequest::Community(CommunityRequest::Channels(
                ChannelRequest::ChannelList(channels::ChannelList {
                    community: self.anchor.clone(),
                }),
            )))
            .await
            .expect("channel list");
        (channels.as_array().into_iter().flatten())
            .find(|c| c["name"] == "general")
            .and_then(|c| c["id"].as_str().map(str::to_owned))
            .expect("a general channel")
    }

    /// Node `i`'s newest messages of the general channel.
    pub async fn history(&self, i: usize, limit: u32) -> Result<Vec<serde_json::Value>, Refused> {
        self.page(i, None, limit).await.map(|page| messages(&page))
    }

    /// Node `i`'s page of the general channel, before `before` when given.
    pub async fn page(
        &self,
        i: usize,
        before: Option<rekindle_types::history_place::HistoryCursor>,
        limit: u32,
    ) -> Result<serde_json::Value, Refused> {
        let channel = self.general_id(i).await;
        let request = ChannelMessageRequest::ChannelMessages(messages::ChannelMessages {
            channel,
            limit,
            before,
        });
        self.nodes[i]
            .call(IpcRequest::Community(CommunityRequest::Messages(request)))
            .await
    }

    /// Whether node `i`'s `get_channel_messages` page holds `body` within
    /// `limit`.
    pub async fn history_holds(&self, i: usize, body: &str, limit: Duration) -> bool {
        eventually(&self.sim, limit, || async {
            self.history(i, 100)
                .await
                .is_ok_and(|page| page.iter().any(|m| m["body"] == body))
        })
        .await
    }

    /// Whether node `i` reads `body` in the general channel within `limit`.
    /// The channel's id comes from the creator, node 0, who never leaves.
    pub async fn reads(&self, i: usize, body: &str, limit: Duration) -> bool {
        let channel = self.general_id(0).await;
        eventually(&self.sim, limit, || async {
            self.nodes[i]
                .call(IpcRequest::Community(CommunityRequest::Messages(
                    ChannelMessageRequest::ChannelMessages(messages::ChannelMessages {
                        channel: channel.clone(),
                        limit: 100,
                        before: None,
                    }),
                )))
                .await
                .is_ok_and(|v| v.to_string().contains(body))
        })
        .await
    }
}

/// The messages of a history page (`HistoryPage`) as the bus answers it.
///
/// # Panics
/// If the answer is a reset.
pub fn messages(page: &serde_json::Value) -> Vec<serde_json::Value> {
    (page["messages"].as_array())
        .unwrap_or_else(|| panic!("not a page of messages: {}", page["status"]))
        .clone()
}
