//! The Host's words for each community or channel capability a member lacks (plan
//! E3.2 S9): the reason a community window shows on a disabled control,
//! based on the cause governance returns (a missing permission, a running
//! timeout, a creator seat, or a channel overwrite). The window renders
//! these words directly.

use chrono::{DateTime, Local, TimeZone as _};
use rekindle_governance::permissions::{
    denied_capabilities, denied_in_channel, denied_permissions, CapabilityDenial,
};
use rekindle_governance::state::GovernanceState;
use rekindle_governance::validate::target::TargetRefusal;
use rekindle_types::dto::community_capability::{
    ChannelDeniedCapabilities, CommunityCapability, DeniedCapabilities,
};
use rekindle_types::id::{ChannelId, PseudonymKey};

use crate::host::community::{ChannelType, CommunityState};

/// A member row's actions before we hold a pseudonym here.
pub(super) const JOIN_UNFINISHED: &str = "You haven't finished joining this community yet.";
/// Every control before the community's first merge.
pub(crate) const NOT_LOADED: &str = "This community's rules have not loaded yet.";
/// Our own row's actions.
pub(super) const YOURSELF: &str = "You can't moderate yourself.";

/// Parse the pseudonym of a joined member.
pub(crate) fn joined_pseudonym(hex: &str) -> Option<PseudonymKey> {
    hex::decode(hex).ok()?.try_into().ok().map(PseudonymKey)
}

/// The Host's words for a moderation action's refusal against one member.
pub(super) fn moderation_words(refusal: TargetRefusal) -> String {
    match refusal {
        TargetRefusal::SeatedCreator => {
            "You can't moderate a creator of this community.".to_owned()
        }
        TargetRefusal::WriterBanned => "You're banned from this community.".to_owned(),
        TargetRefusal::Missing { permission } => format!("You need the {permission} permission."),
        TargetRefusal::Rank => {
            "You can't moderate someone at or above your highest role.".to_owned()
        }
        TargetRefusal::NoRoles => "This community has no roles yet.".to_owned(),
        TargetRefusal::NoAssignableRoles => "There are no roles you can assign.".to_owned(),
    }
}

/// `member`'s denied capabilities in `state` at `now_secs`, worded.
pub(super) fn denied_of(
    member: &PseudonymKey,
    state: &GovernanceState,
    now_secs: u64,
) -> DeniedCapabilities {
    denied_capabilities(member, state, now_secs)
        .into_iter()
        .map(|(cap, denial)| (cap, words(cap, denial, now_secs)))
        .collect()
}

/// `member`'s denied channel capabilities in `channel` of `state` at
/// `now_secs`, worded.
pub(crate) fn channel_denied_of(
    member: &PseudonymKey,
    channel: &ChannelId,
    state: &GovernanceState,
    now_secs: u64,
) -> ChannelDeniedCapabilities {
    denied_in_channel(member, channel, state, now_secs)
        .into_iter()
        .map(|(cap, denial)| (cap, denial_words(denial, now_secs)))
        .collect()
}

/// The controls of `channel` (hex) of `c` we may not use, with the Host's
/// reasons (plan E3.2 S9); before the first merge every one.
pub(super) fn channel_view_denied(
    c: &CommunityState,
    channel: &str,
    channel_type: ChannelType,
    lock: Option<&str>,
    now_secs: u64,
) -> rekindle_types::dto::community_capability::ChannelDeniedCapabilities {
    use rekindle_types::dto::community_capability::ChannelCapability;
    let me = c.my_pseudonym_key.as_deref().and_then(joined_pseudonym);
    let id = ChannelId::from_hex(channel);
    match (c.governance_state.as_ref(), me, id) {
        (Some(gov), Some(me), Some(id)) => {
            use rekindle_types::permissions::MANAGE_COMMUNITY;
            let mut denied = channel_denied_of(&me, &id, gov, now_secs);
            let posting_reason = lock.map(str::to_owned).or_else(|| {
                if channel_type == ChannelType::Announcement {
                    require_permissions(&me, None, gov, now_secs, MANAGE_COMMUNITY).err()
                } else {
                    None
                }
            });
            if let Some(reason) = posting_reason {
                denied.insert(ChannelCapability::SendMessages, reason);
            }
            denied
        }
        _ => (ChannelCapability::ALL.into_iter())
            .map(|cap| (cap, NOT_LOADED.to_owned()))
            .collect(),
    }
}

/// Check every required bit and word each refusal from the same snapshot.
pub(super) fn require_permissions(
    member: &PseudonymKey,
    channel: Option<&ChannelId>,
    state: &GovernanceState,
    now_secs: u64,
    required: u64,
) -> Result<(), String> {
    let denials = denied_permissions(member, channel, state, now_secs, required)
        .ok_or("Invalid permission requirement.")?;
    if denials.is_empty() {
        return Ok(());
    }
    let reasons: Vec<_> = denials
        .into_iter()
        .map(|denial| denial_words(denial, now_secs))
        .collect();
    Err(reasons.join(" "))
}

fn words(cap: CommunityCapability, denial: CapabilityDenial, now_secs: u64) -> String {
    match (cap, denial) {
        (CommunityCapability::OfferSuccessor, CapabilityDenial::NotCreator) => {
            "Only a creator of this community can offer a successor community.".to_owned()
        }
        (_, denial) => denial_words(denial, now_secs),
    }
}

pub(crate) fn denial_words(denial: CapabilityDenial, now_secs: u64) -> String {
    match denial {
        CapabilityDenial::Missing { permission } => {
            format!("You need the {permission} permission.")
        }
        CapabilityDenial::TimedOut {
            until_secs,
            permission,
        } => {
            let remaining = until_secs.saturating_sub(now_secs);
            let unit = if remaining == 1 { "second" } else { "seconds" };
            let until = clock(until_secs, now_secs);
            format!(
                "You're timed out until {until} ({remaining} {unit} remaining). {permission} is unavailable during the timeout."
            )
        }
        CapabilityDenial::NotCreator => "Only a creator of this community can do this.".to_owned(),
        CapabilityDenial::ChannelDenied { permission } => {
            format!("{permission} is turned off for you in this channel.")
        }
    }
}

/// `until_secs` on the local clock: `HH:MM` on the same local day as
/// `now_secs`, else with its date (`Dec 3, HH:MM`).
pub(super) fn clock(until_secs: u64, now_secs: u64) -> String {
    let local = |secs: u64| -> Option<DateTime<Local>> {
        Local.timestamp_opt(i64::try_from(secs).ok()?, 0).single()
    };
    match (local(until_secs), local(now_secs)) {
        (Some(until), Some(now)) if until.date_naive() == now.date_naive() => {
            until.format("%H:%M").to_string()
        }
        (Some(until), _) => until.format("%b %-d, %H:%M").to_string(),
        // Past what the clock can show: the instant in seconds, still exact.
        (None, _) => format!("unix time {until_secs}"),
    }
}

#[cfg(test)]
#[path = "capability_words_tests.rs"]
mod tests;
