//! A community's channels, read from its merged governance:
//! `ChannelCreated`, `ChannelUpdated` and `ChannelArchived` are their one
//! authority.

use rekindle_governance_runtime::deps::GovernanceRuntimeDeps as _;
use rekindle_types::display::ChannelOverviewDisplay;
use rekindle_types::id::ChannelId;

use super::HostGovernance;

impl HostGovernance {
    /// Every live channel, sorted by position then name so two peers list
    /// one community identically.
    pub(crate) fn channel_overviews(&self, community_id: &str) -> Vec<ChannelOverviewDisplay> {
        let Some(gov) = self.ctx.communities.governance_state(community_id) else {
            return Vec::new();
        };
        let keys = self.keys();
        let mut out: Vec<ChannelOverviewDisplay> = gov
            .channels
            .iter()
            .map(|(channel_id, channel)| ChannelOverviewDisplay {
                id: hex::encode(channel_id.0),
                name: channel.name.clone(),
                kind: channel.channel_type.clone(),
                category_id: channel.category_id.map(|c| hex::encode(c.0)),
                topic: channel.topic.clone().unwrap_or_default(),
                // The generation of the text key we hold for the channel (its
                // `scope_for_text`), the one a send seals with; 0 when none is
                // held (A/B finding R1-7: 0 shown while 1-3 was held).
                mek_generation: keys
                    .current_epoch(community_id, keys.scope_for_text(community_id, *channel_id))
                    .map_or(0, |epoch| epoch.0),
                // v1.0 per-member DhtLog spine. Nothing writes one any more.
                log_key: None,
                sort_order: u16::try_from(channel.position).unwrap_or(u16::MAX),
                slowmode_seconds: channel.slowmode_seconds,
            })
            .collect();
        out.sort_by(|a, b| {
            a.sort_order
                .cmp(&b.sort_order)
                .then_with(|| a.name.cmp(&b.name))
        });
        out
    }

    /// The channel `named` is the id of, or the name of when no other
    /// channel has it.
    pub(crate) fn channel_named(&self, community_id: &str, named: &str) -> Option<ChannelId> {
        let gov = self.ctx.communities.governance_state(community_id)?;
        if let Some(id) = gov.channels.keys().find(|id| hex::encode(id.0) == named) {
            return Some(*id);
        }
        let mut called = gov
            .channels
            .iter()
            .filter(|(_, channel)| channel.name == named)
            .map(|(id, _)| *id);
        let id = called.next()?;
        called.next().is_none().then_some(id)
    }
}
