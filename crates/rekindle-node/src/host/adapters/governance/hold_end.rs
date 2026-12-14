//! Community departure reasons and their subscription events.

/// Why our hold of a community ends, which names the one event every
/// frontend hears when its store entry goes (one event per cause).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldEnd {
    /// Our leave: `Forgotten`.
    Left,
    /// The join call's own refusal, before the community was announced
    /// (`SelfJoined`): the call's error tells the caller; `Forgotten` is a
    /// no-op on every frontend that never listed it.
    JoinRefusedAtOnce,
    /// The inviter refused a join after it returned (plan E3.1/JN1): only
    /// `JoinWithdrawn`, so a community window holding it keeps it and
    /// shows the withdrawal in place (plan JW ruling).
    JoinWithdrawn(rekindle_types::join_refusal::JoinRefusal, [u8; 32]),
    /// Our Forget of a community we were removed from: `Forgotten`.
    ForgetAfterRemoval,
}

impl HoldEnd {
    /// The event every frontend hears for this end of `community`, whose
    /// name the Host held as `name` and whose view at its withdrawal was
    /// `held` (both said only by `JoinWithdrawn`).
    pub(super) fn event(
        self,
        community: &str,
        name: &str,
        held: Option<rekindle_types::dto::community::WithdrawnCommunity>,
    ) -> rekindle_types::subscription_events::SubscriptionEvent {
        use rekindle_types::subscription_events::{MembershipEvent, SubscriptionEvent};
        let community = community.to_owned();
        SubscriptionEvent::Membership(match self {
            Self::Left | Self::JoinRefusedAtOnce | Self::ForgetAfterRemoval => {
                MembershipEvent::Forgotten {
                    community,
                    posting_disabled_reason: (self == Self::Left)
                        .then(|| "You left this community.".into()),
                }
            }
            Self::JoinWithdrawn(reason, op) => MembershipEvent::JoinWithdrawn {
                community,
                name: name.to_owned(),
                reason,
                reason_text: reason.withdrawn_text(),
                op: hex::encode(op),
                posting_disabled_reason: "Posting is disabled because the join was refused.".into(),
                held: held.map(Box::new),
            },
        })
    }
}

impl super::HostGovernance {
    /// Drop `id`'s store entry and tell every frontend, once, why: the one
    /// step of each self-removal that ends our hold of a community
    /// ([`HoldEnd`]). `Forgotten` (a leave, a Forget after a removal) is
    /// device-scoped (`EventScope::Device`), so it reaches the buddy list,
    /// every community window, the CLI and the TUI although the
    /// community's subscription state is already torn down. A withdrawn
    /// join publishes only `JoinWithdrawn` (desktop audience: every
    /// post-login window): the buddy list and the TUI drop the community,
    /// a community window holding it keeps it and shows the withdrawal. A
    /// repeat for a community already gone is a no-op on every frontend.
    ///
    /// A withdrawn join's event is kept as session state
    /// ([`crate::host::join_withdrawal`]): a community window that reads
    /// its list or subscribes after the entry is gone is still handed the
    /// withdrawal in its standing snapshot, so it shows it in place.
    pub(super) fn drop_community_entry(&self, id: &str, end: HoldEnd) {
        let name = self.held_name(id);
        let announced = end == HoldEnd::Left
            && self
                .ctx
                .communities
                .map()
                .read()
                .get(id)
                .is_some_and(|state| state.departing);
        self.ctx.communities.remove(id);
        if announced {
            return;
        }
        // The community as this user held it before the refusal was
        // applied (`withdraw_refused_join` kept it): the withdrawal carries it.
        let held = matches!(end, HoldEnd::JoinWithdrawn(..))
            .then(|| self.ctx.communities.take_withdrawn(id))
            .flatten();
        let event = end.event(id, &name, held);
        if matches!(end, HoldEnd::JoinWithdrawn(..)) {
            crate::host::join_withdrawal::hold(&self.ctx, id, event);
        } else {
            self.ctx.publish_event(event);
        }
    }

    /// `id`'s name as the store holds it, or empty for one it does not.
    pub(super) fn held_name(&self, id: &str) -> String {
        (self.ctx.communities.map().read().get(id)).map_or_default(|state| state.name.clone())
    }
}
