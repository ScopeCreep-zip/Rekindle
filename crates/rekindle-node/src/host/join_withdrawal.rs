//! A withdrawn join as session state (plan E3.1/JN1, JW ruling; defect
//! 160): the Host forgets the community, then keeps its `JoinWithdrawn` as
//! the journal's keyed state ([`rekindle_events::SessionJournal::publish_state`])
//! instead of saying it once. A community window that read its list after
//! the entry was dropped, or subscribed after the event, is handed it in its
//! standing snapshot and shows the withdrawal in place; a live subscriber
//! hears it exactly once, as before.
//!
//! The state ends when the community's own window closes (the banner's
//! dismissal is that window's close control), when we join the community
//! again, or with the session (`SessionJournal::begin` at lock and unlock).
//!
//! While it holds, the withdrawal's `held` view (the community as this
//! user held it at the withdrawal) answers the community window's reads:
//! its members as held and an empty message page, never a "not found", so
//! selecting the community, a late load and a retried one all show what the
//! Host held (JW ruling).
//!
//! Nothing here logs the community or its name: the state key names the
//! community, so only the category is said.

use rekindle_types::dto::community::WithdrawnCommunity;
use rekindle_types::subscription_events::{MembershipEvent, SubscriptionEvent};

use crate::daemon::dispatch::DaemonContext;

/// The journal's state key for `community`'s withdrawal.
fn key(community: &str) -> String {
    format!("join-withdrawn:{community}")
}

/// Keep `event` (the community's `JoinWithdrawn`) as `community`'s
/// withdrawal: sent live once, and in every later standing snapshot.
pub(crate) fn hold(ctx: &DaemonContext, community: &str, event: SubscriptionEvent) {
    ctx.publish_state(&key(community), event);
}

/// `community`'s withdrawal ended: no later window is handed it. A
/// community without one is a no-op.
pub(crate) fn dismiss(ctx: &DaemonContext, community: &str) {
    ctx.journal.clear_state(&key(community));
}

/// The communities whose withdrawal the session still holds, oldest first.
pub(crate) fn held(ctx: &DaemonContext) -> Vec<String> {
    ctx.journal
        .standing()
        .into_iter()
        .filter_map(|sequenced| match sequenced.event {
            SubscriptionEvent::Membership(MembershipEvent::JoinWithdrawn { community, .. }) => {
                Some(community)
            }
            _ => None,
        })
        .collect()
}

/// Every withdrawal the session holds that carries a held view, as
/// `(community, view)`.
fn held_views(ctx: &DaemonContext) -> Vec<(String, WithdrawnCommunity)> {
    ctx.journal
        .standing()
        .into_iter()
        .filter_map(|sequenced| match sequenced.event {
            SubscriptionEvent::Membership(MembershipEvent::JoinWithdrawn {
                community,
                held: Some(held),
                ..
            }) => Some((community, *held)),
            _ => None,
        })
        .collect()
}

/// `community`'s view at its withdrawal, while the session holds it.
pub(crate) fn held_view(ctx: &DaemonContext, community: &str) -> Option<WithdrawnCommunity> {
    held_views(ctx)
        .into_iter()
        .find_map(|(id, held)| (id == community).then_some(held))
}

/// Whether `channel` is a channel of a community whose withdrawal the
/// session holds, as its held view lists it.
pub(crate) fn holds_channel(ctx: &DaemonContext, channel: &str) -> bool {
    held_views(ctx)
        .iter()
        .any(|(_, held)| held.view.channels.iter().any(|c| c.id == channel))
}
