//! A community's channels and categories (plan E3.1 E1): their list,
//! creation, edits, order and overwrites. Each request's names and ids are
//! resolved here; the entries are the Host's
//! (`host/adapters/governance/channel_admin.rs`).

use std::future::{ready, Future};

use rekindle_governance_runtime::channels::NewChannel;
use rekindle_ipc::protocol::community::channels::{
    CategoryCreate, CategoryDelete, CategoryRename, CategoryReorder, ChannelCreate, ChannelDelete,
    ChannelList, ChannelMove, ChannelOverwriteDelete, ChannelOverwriteSet, ChannelRename,
    ChannelReorder, ChannelSetForumTags, ChannelSetSlowmode, ChannelSetTopic, ChannelUpdate,
};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};
use rekindle_types::dto::community_acts::{CategoryMade, ChannelMade, EntryWritten};
use rekindle_types::governance::GovernanceEntry;
use rekindle_types::id::{CategoryId, ChannelId};

use super::{id16, written, Communities};
use crate::daemon::dispatch::runtime_refused;
use crate::host::adapters::governance::channel_admin::ChannelAdminOp;

fn category(category_id: &str) -> Result<CategoryId, Refusal> {
    id16(category_id, "category").map(CategoryId)
}

impl Communities<'_> {
    /// The channel `named` of `community`, by its id or its name.
    pub(super) fn channel_id(&self, community: &str, named: &str) -> Result<ChannelId, Refusal> {
        self.governance()
            .channel_named(community, named)
            .ok_or_else(|| Refusal::new(404, "channel not found"))
    }

    /// Write `op` on `community`.
    async fn administer(&self, community: &str, op: ChannelAdminOp) -> Result<(), Refusal> {
        self.governance()
            .channel_admin(community, op)
            .await
            .map_err(|e| runtime_refused(&e, "channel admin"))
    }

    /// Write one entry about a channel, and store what it changes.
    async fn write_channel(
        &self,
        community: &str,
        entry: GovernanceEntry,
        what: &str,
    ) -> Result<EntryWritten, Refusal> {
        let governance = self.governance();
        let outcome =
            rekindle_governance_runtime::apply::write_entry(&governance, community, entry)
                .await
                .map_err(|e| runtime_refused(&e, what))?;
        governance.persist_governance_snapshot(community).await;
        Ok(written(&outcome))
    }

    /// Where a new channel goes: after every channel.
    fn next_channel_position(&self, community: &str) -> u32 {
        self.ctx
            .communities
            .governance_state(community)
            .and_then(|gov| gov.channels.values().map(|channel| channel.position).max())
            .map_or(0, |last| last.saturating_add(1))
    }
}

/// A `ChannelUpdated` of the fields a request names. The merge is LWW per
/// field, so the others stay `None`: echoing a current value back would let
/// a stale update undo a concurrent change the caller never mentioned.
fn updated(
    channel_id: ChannelId,
    name: Option<String>,
    topic: Option<String>,
    slowmode_seconds: Option<u32>,
) -> GovernanceEntry {
    GovernanceEntry::ChannelUpdated {
        channel_id,
        name,
        topic,
        forum_tags: None,
        position: None,
        slowmode_seconds,
        nsfw: None,
        category_id: None,
    }
}

impl Handle<ChannelList> for Communities<'_> {
    fn handle(&self, r: ChannelList) -> impl Future<Output = Answer<ChannelList>> + Send {
        ready(
            self.anchor(&r.community)
                .map(|community| self.governance().channel_overviews(&community)),
        )
    }
}

impl Handle<ChannelCreate> for Communities<'_> {
    async fn handle(&self, r: ChannelCreate) -> Answer<ChannelCreate> {
        let community = self.anchor(&r.community)?;
        let name = r.name.trim().to_owned();
        let channel = NewChannel {
            name: name.clone(),
            channel_type: r.kind.clone(),
            category_id: r.category.as_deref().map(category).transpose()?,
            position: self.next_channel_position(&community),
            parent_voice_channel_id: r
                .parent_voice_channel
                .as_deref()
                .map(|id| id16(id, "channel").map(ChannelId))
                .transpose()?,
        };
        let governance = self.governance();
        let id =
            rekindle_governance_runtime::channels::create_channel(&governance, &community, channel)
                .await
                .map_err(|e| runtime_refused(&e, "channel create"))?
                .channel_id_hex;

        // A topic and a slowmode are not `ChannelCreated` fields but an
        // update of the channel. It stands even if this second write fails,
        // so that is a warning, not a refusal: the caller has its id, and
        // can set them again.
        let slowmode = (r.slowmode_seconds != 0).then_some(r.slowmode_seconds);
        if r.topic.is_some() || slowmode.is_some() {
            let entry = updated(ChannelId(id16(&id, "channel")?), None, r.topic, slowmode);
            let set =
                rekindle_governance_runtime::apply::write_entry(&governance, &community, entry);
            if let Err(e) = set.await {
                tracing::warn!(error = %e, "channel created without its topic and slowmode");
            }
        }
        governance.persist_governance_snapshot(&community).await;
        Ok(ChannelMade {
            id,
            name,
            kind: r.kind,
        })
    }
}

/// Archived, not deleted. The members' records still hold every message
/// written to it, and a record's delete is local only, so this is a
/// statement about what is shown and claims no removal from the network.
impl Handle<ChannelDelete> for Communities<'_> {
    async fn handle(&self, r: ChannelDelete) -> Answer<ChannelDelete> {
        let community = self.anchor(&r.community)?;
        let channel_id = self.channel_id(&community, &r.channel_id)?;
        let entry = GovernanceEntry::ChannelArchived { channel_id };
        self.write_channel(&community, entry, "channel delete")
            .await
    }
}

impl Handle<ChannelUpdate> for Communities<'_> {
    async fn handle(&self, r: ChannelUpdate) -> Answer<ChannelUpdate> {
        let community = self.anchor(&r.community)?;
        let channel = self.channel_id(&community, &r.channel_id)?;
        let entry = updated(channel, r.name, r.topic, r.slowmode_seconds);
        self.write_channel(&community, entry, "channel update")
            .await
    }
}

impl Handle<ChannelRename> for Communities<'_> {
    async fn handle(&self, r: ChannelRename) -> Answer<ChannelRename> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::Rename {
            channel: self.channel_id(&community, &r.channel_id)?,
            name: r.name.trim().to_owned(),
        };
        self.administer(&community, op).await
    }
}

impl Handle<ChannelMove> for Communities<'_> {
    async fn handle(&self, r: ChannelMove) -> Answer<ChannelMove> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::Move {
            channel: self.channel_id(&community, &r.channel_id)?,
            category: r.category.as_deref().map(category).transpose()?,
        };
        self.administer(&community, op).await
    }
}

impl Handle<ChannelReorder> for Communities<'_> {
    async fn handle(&self, r: ChannelReorder) -> Answer<ChannelReorder> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::Reorder {
            channels: (r.channel_ids.iter())
                .map(|id| self.channel_id(&community, id))
                .collect::<Result<_, _>>()?,
        };
        self.administer(&community, op).await
    }
}

impl Handle<ChannelSetTopic> for Communities<'_> {
    async fn handle(&self, r: ChannelSetTopic) -> Answer<ChannelSetTopic> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::SetTopic {
            channel: self.channel_id(&community, &r.channel_id)?,
            topic: r.topic,
        };
        self.administer(&community, op).await
    }
}

impl Handle<ChannelSetForumTags> for Communities<'_> {
    async fn handle(&self, r: ChannelSetForumTags) -> Answer<ChannelSetForumTags> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::SetForumTags {
            channel: self.channel_id(&community, &r.channel_id)?,
            tags: (r.forum_tags.iter())
                .map(|tag| tag.trim().to_owned())
                .collect(),
        };
        self.administer(&community, op).await
    }
}

impl Handle<ChannelSetSlowmode> for Communities<'_> {
    async fn handle(&self, r: ChannelSetSlowmode) -> Answer<ChannelSetSlowmode> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::SetSlowmode {
            channel: self.channel_id(&community, &r.channel_id)?,
            seconds: r.seconds,
        };
        self.administer(&community, op).await
    }
}

impl Handle<ChannelOverwriteSet> for Communities<'_> {
    async fn handle(&self, r: ChannelOverwriteSet) -> Answer<ChannelOverwriteSet> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::OverwriteSet {
            channel: self.channel_id(&community, &r.channel_id)?,
            target_type: r.target_type,
            target_id: r.target_id,
            allow: r.allow,
            deny: r.deny,
        };
        self.administer(&community, op).await
    }
}

impl Handle<ChannelOverwriteDelete> for Communities<'_> {
    async fn handle(&self, r: ChannelOverwriteDelete) -> Answer<ChannelOverwriteDelete> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::OverwriteDelete {
            channel: self.channel_id(&community, &r.channel_id)?,
            target_type: r.target_type,
            target_id: r.target_id,
        };
        self.administer(&community, op).await
    }
}

impl Handle<CategoryCreate> for Communities<'_> {
    async fn handle(&self, r: CategoryCreate) -> Answer<CategoryCreate> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .create_category(&community, r.name.trim().to_owned())
            .await
            .map(|id| CategoryMade {
                category_id: hex::encode(id.0),
            })
            .map_err(|e| runtime_refused(&e, "category create"))
    }
}

impl Handle<CategoryDelete> for Communities<'_> {
    async fn handle(&self, r: CategoryDelete) -> Answer<CategoryDelete> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::CategoryDelete {
            category: category(&r.category_id)?,
        };
        self.administer(&community, op).await
    }
}

impl Handle<CategoryRename> for Communities<'_> {
    async fn handle(&self, r: CategoryRename) -> Answer<CategoryRename> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::CategoryRename {
            category: category(&r.category_id)?,
            name: r.name.trim().to_owned(),
        };
        self.administer(&community, op).await
    }
}

impl Handle<CategoryReorder> for Communities<'_> {
    async fn handle(&self, r: CategoryReorder) -> Answer<CategoryReorder> {
        let community = self.anchor(&r.community)?;
        let op = ChannelAdminOp::CategoryReorder {
            categories: (r.category_ids.iter())
                .map(|id| category(id))
                .collect::<Result<_, _>>()?,
        };
        self.administer(&community, op).await
    }
}
