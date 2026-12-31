//! A community on simulated nodes: created by node 0, joined by the others
//! through invites, and asked about through each node's own Host.

use std::time::Duration;

use rekindle_ipc::protocol::{
    community::lifecycle, community::messages, ChannelMessageRequest, CommunityRequest, IpcRequest,
    LifecycleRequest,
};
use rekindle_netsim::Netsim;

use crate::harness::{eventually, start, Refused, SimNode};

/// The name every netsim community is created with.
pub const COMMUNITY_NAME: &str = "Netsim";

/// A community node 0 created, with every other node joined through an
/// invite of its own, after each joiner lists it.
pub struct Community {
    pub sim: Netsim,
    pub nodes: Vec<SimNode>,
    pub anchor: String,
    /// The last invite link (its secrets carry the slot seed).
    pub link: String,
}

impl Community {
    /// `n` nodes with identities; node 0 creates "Netsim" and every other
    /// node joins.
    pub async fn of(n: usize, seed: u64) -> Self {
        let mut community = Self::create(n, seed).await;
        for i in 1..n {
            community.join(i).await;
        }
        community
    }

    /// `n` nodes with identities; node 0 creates "Netsim"; nobody joins.
    pub async fn create(n: usize, seed: u64) -> Self {
        Self::create_on(start(n, seed).await).await
    }

    /// [`Self::create`] on nodes already started (`start_with`'s modes).
    pub async fn create_on((sim, mut nodes): (Netsim, Vec<SimNode>)) -> Self {
        for (i, node) in nodes.iter_mut().enumerate() {
            node.unlock_new_identity(&format!("member{i}")).await;
        }
        let created = nodes[0]
            .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
                LifecycleRequest::CommunityCreate(lifecycle::CommunityCreate {
                    name: COMMUNITY_NAME.into(),
                    description: String::new(),
                    approval_required: false,
                    co_creators: Vec::new(),
                }),
            )))
            .await;
        let anchor = created["anchor"]
            .as_str()
            .expect("an anchor key")
            .to_string();
        Self {
            sim,
            nodes,
            anchor,
            link: String::new(),
        }
    }

    /// A one-use invite from node 0; kept as [`link`](Self::link).
    pub async fn invite(&mut self) -> String {
        self.invite_for(1).await
    }

    /// Node `i` joins through a fresh invite, and lists the community.
    pub async fn join(&mut self, i: usize) {
        let link = self.invite().await;
        self.join_with(i, link).await;
    }

    /// A `uses`-use invite from node 0; kept as [`link`](Self::link).
    pub async fn invite_for(&mut self, uses: u32) -> String {
        let invite = self.nodes[0]
            .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
                LifecycleRequest::InviteCreate(lifecycle::InviteCreate {
                    community: self.anchor.clone(),
                    max_uses: uses,
                    expires_seconds: None,
                }),
            )))
            .await;
        self.link = invite["url"].as_str().expect("an invite link").to_string();
        self.link.clone()
    }

    /// Node `i` joins through `link`, and lists the community and holds
    /// its key.
    pub async fn join_with(&self, i: usize, link: String) {
        self.join_as(i, link, None).await;
    }

    /// [`join_with`](Self::join_with), to go by `name` there.
    pub async fn join_as(&self, i: usize, link: String, name: Option<&str>) {
        self.nodes[i]
            .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
                LifecycleRequest::CommunityJoin(lifecycle::CommunityJoin {
                    invite: link,
                    display_name: name.map(str::to_owned),
                }),
            )))
            .await;
        let listed = eventually(&self.sim, Duration::from_secs(60), || async {
            self.nodes[i]
                .call(IpcRequest::Community(CommunityRequest::Lifecycle(
                    LifecycleRequest::CommunityList(lifecycle::CommunityList),
                )))
                .await
                .is_ok_and(|v| v.to_string().contains(&self.anchor))
        })
        .await;
        assert!(listed, "node {i} lists the community");
        // The invite carries no community key (D11): the join is complete
        // once the key a member answered with is installed.
        let keyed = eventually(&self.sim, Duration::from_secs(60), || async {
            let held = self.mek_list(i).await;
            !(held.is_null()
                || held.as_array().is_some_and(Vec::is_empty)
                || held.as_object().is_some_and(serde_json::Map::is_empty))
        })
        .await;
        assert!(keyed, "node {i} holds the community key");
        // A community named rather than keyed answers the same keys (the
        // CLI's `key mek list --community <name>`, live A/B finding 10),
        // while the name names one: a shared name names none.
        let listed = self.nodes[i]
            .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
                LifecycleRequest::CommunityList(lifecycle::CommunityList),
            )))
            .await;
        let named: Vec<&str> = listed.as_array().map_or_else(Vec::new, |all| {
            all.iter()
                .filter(|c| {
                    c.get("name").and_then(serde_json::Value::as_str) == Some(COMMUNITY_NAME)
                })
                .filter_map(|c| c.get("anchor").and_then(serde_json::Value::as_str))
                .collect()
        });
        if named != [self.anchor.as_str()] {
            return;
        }
        let by_name = self.nodes[i]
            .ok(IpcRequest::Community(CommunityRequest::Messages(
                ChannelMessageRequest::MekList(messages::MekList {
                    community: COMMUNITY_NAME.into(),
                }),
            )))
            .await;
        assert_eq!(
            by_name,
            self.mek_list(i).await,
            "node {i} lists its keys by name"
        );
    }

    /// Node `i`'s held key generations.
    pub async fn mek_list(&self, i: usize) -> serde_json::Value {
        self.nodes[i]
            .ok(IpcRequest::Community(CommunityRequest::Messages(
                ChannelMessageRequest::MekList(messages::MekList {
                    community: self.anchor.clone(),
                }),
            )))
            .await
    }

    /// Node `i`'s community info.
    pub async fn info(&self, i: usize) -> serde_json::Value {
        self.nodes[i]
            .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
                LifecycleRequest::CommunityInfo(lifecycle::CommunityInfo {
                    anchor: self.anchor.clone(),
                }),
            )))
            .await
    }

    /// Node `i`'s pseudonym in the community.
    pub async fn pseudonym(&self, i: usize) -> String {
        self.info(i).await["our_pseudonym"]
            .as_str()
            .expect("a pseudonym")
            .to_string()
    }

    /// Whether node `i` sees itself holding `role_id` within a minute.
    pub async fn holds_role(&self, i: usize, role_id: &str) -> bool {
        eventually(&self.sim, Duration::from_secs(60), || async {
            self.info(i).await["our_roles"]
                .as_array()
                .is_some_and(|roles| roles.iter().any(|r| r.as_str() == Some(role_id)))
        })
        .await
    }

    /// Post `body` from node `i` to the general channel.
    pub async fn post(&self, i: usize, body: &str) -> Result<serde_json::Value, Refused> {
        self.nodes[i]
            .call(IpcRequest::Community(CommunityRequest::Messages(
                ChannelMessageRequest::ChannelSend(messages::ChannelSend {
                    community: self.anchor.clone(),
                    channel: "general".into(),
                    body: body.into(),
                    reply_to: None,
                    draft: None,
                }),
            )))
            .await
    }
}
