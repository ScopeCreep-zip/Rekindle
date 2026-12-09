//! Community departure reasons and their subscription events.

use rekindle_types::dto::community::{
    CommunityWithdrawalView, WithdrawalAction, WithdrawalControls, WITHDRAWN_ACTION,
    WITHDRAWN_POSTING,
};
use rekindle_types::dto::community_capability::{ChannelCapability, CommunityCapability};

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
    /// The event every frontend hears for this end of `community`.
    pub(super) fn event(
        self,
        community: &str,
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
            Self::JoinWithdrawn(reason, op) => {
                let CommunityWithdrawalView {
                    reason_text,
                    op,
                    posting_disabled_reason,
                    controls,
                } = withdrawal_of(reason, op);
                MembershipEvent::JoinWithdrawn {
                    community,
                    reason,
                    reason_text,
                    op,
                    posting_disabled_reason,
                    controls,
                }
            }
        })
    }

    /// A withdrawn join in the Host's words: what `JoinWithdrawn` says and
    /// the kept view carries (plan JW). `None` for every other end.
    pub(super) fn withdrawal(self) -> Option<CommunityWithdrawalView> {
        match self {
            Self::JoinWithdrawn(reason, op) => Some(withdrawal_of(reason, op)),
            Self::Left | Self::JoinRefusedAtOnce | Self::ForgetAfterRemoval => None,
        }
    }
}

fn withdrawal_of(
    reason: rekindle_types::join_refusal::JoinRefusal,
    op: [u8; 32],
) -> CommunityWithdrawalView {
    let reason_text = reason.withdrawn_text();
    CommunityWithdrawalView {
        posting_disabled_reason: WITHDRAWN_POSTING.into(),
        controls: WithdrawalControls {
            community: CommunityCapability::ALL
                .into_iter()
                .map(|cap| (cap, WITHDRAWN_ACTION.into()))
                .collect(),
            channel: ChannelCapability::ALL
                .into_iter()
                .map(|cap| (cap, WITHDRAWN_ACTION.into()))
                .collect(),
            actions: [
                WithdrawalAction::Settings,
                WithdrawalAction::JoinVoice,
                WithdrawalAction::JoinGameServer,
                WithdrawalAction::ChannelNotifications,
                WithdrawalAction::SearchCommunity,
                WithdrawalAction::SearchMembers,
                WithdrawalAction::ViewPins,
                WithdrawalAction::ViewThreads,
            ]
            .into_iter()
            .map(|action| (action, WITHDRAWN_ACTION.into()))
            .collect(),
        },
        reason_text,
        op: hex::encode(op),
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
    pub(super) fn drop_community_entry(&self, id: &str, end: HoldEnd) {
        let announced = end == HoldEnd::Left
            && self
                .ctx
                .communities
                .map()
                .read()
                .get(id)
                .is_some_and(|state| state.departing);
        self.ctx.communities.remove(id);
        if !announced {
            self.ctx.publish_event(end.event(id));
        }
    }

    /// Dismiss the retained withdrawal locally, serialized with re-joins.
    pub(crate) async fn leave_withdrawn(&self, id: &str) -> bool {
        let lock = self.ctx.community_joins.of(id);
        let _joining = lock.lock().await;
        if !self.ctx.communities.dismiss_withdrawn(id) {
            return false;
        }
        self.ctx.publish_event(HoldEnd::Left.event(id));
        true
    }
}

/// The retained window uses one refusal for every action requiring membership.
/// The denial map also carries it for controls that read specific permissions.
pub(super) fn project_withdrawal(
    view: &mut rekindle_types::dto::community::CommunityView,
    withdrawal: CommunityWithdrawalView,
) {
    view.denied.clone_from(&withdrawal.controls.community);
    for channel in &mut view.channels {
        channel.denied.clone_from(&withdrawal.controls.channel);
    }
    view.withdrawn = Some(withdrawal);
}
