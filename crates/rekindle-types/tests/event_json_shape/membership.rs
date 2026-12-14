//! `MembershipEvent` samples.

use rekindle_types::subscription_events::{MembershipEvent, SubscriptionEvent};

use crate::{community, pk, text, Sample};

pub const NAMES: &[&str] = &[
    "joinRequested",
    "membersRefreshed",
    "memberDiscovered",
    "joinProgress",
    "joined",
    "selfJoined",
    "joinWithdrawn",
    "memberCardChanged",
    "left",
    "forgotten",
    "removed",
    "kicked",
    "banned",
    "unbanned",
    "timedOut",
    "timeoutRemoved",
    "timeoutStatusChanged",
    "rolesChanged",
    "onboardingCompleted",
    "onboardingAnswersSubmitted",
];

pub fn variant_name(e: &MembershipEvent) -> &'static str {
    match e {
        MembershipEvent::JoinRequested { .. } => "joinRequested",
        MembershipEvent::MembersRefreshed { .. } => "membersRefreshed",
        MembershipEvent::MemberDiscovered { .. } => "memberDiscovered",
        MembershipEvent::JoinProgress { .. } => "joinProgress",
        MembershipEvent::Joined { .. } => "joined",
        MembershipEvent::SelfJoined { .. } => "selfJoined",
        MembershipEvent::JoinWithdrawn { .. } => "joinWithdrawn",
        MembershipEvent::MemberCardChanged { .. } => "memberCardChanged",
        MembershipEvent::Left { .. } => "left",
        MembershipEvent::Forgotten { .. } => "forgotten",
        MembershipEvent::Removed { .. } => "removed",
        MembershipEvent::Kicked { .. } => "kicked",
        MembershipEvent::Banned { .. } => "banned",
        MembershipEvent::Unbanned { .. } => "unbanned",
        MembershipEvent::TimedOut { .. } => "timedOut",
        MembershipEvent::TimeoutRemoved { .. } => "timeoutRemoved",
        MembershipEvent::TimeoutStatusChanged { .. } => "timeoutStatusChanged",
        MembershipEvent::RolesChanged { .. } => "rolesChanged",
        MembershipEvent::OnboardingCompleted { .. } => "onboardingCompleted",
        MembershipEvent::OnboardingAnswersSubmitted { .. } => "onboardingAnswersSubmitted",
    }
}

/// A withdrawn community as the Host held it: one channel, one member.
fn withdrawn_community() -> rekindle_types::dto::community::WithdrawnCommunity {
    serde_json::from_value(serde_json::json!({
        "view": {
            "id": community(),
            "name": "Lan Night",
            "description": null,
            "channels": [{
                "id": "c0".repeat(16),
                "name": "general",
                "channelType": "text",
                "notificationLevel": "all"
            }],
            "categories": [],
            "myRole": null,
            "myRoleIds": [],
            "myPermissions": "0",
            "myChannelPermissions": {},
            "weAreCreator": false,
            "denied": {},
            "roles": [],
            "myPseudonymKey": pk('a'),
            "mekGeneration": 1,
            "memberRegistryKey": null,
            "anchor": null,
            "onboardingComplete": true,
            "myDisplayName": "Ari",
            "deviceReEnrol": {
                "label": "Re-enrol",
                "statusText": "This device is enrolled.",
                "disabledReason": null,
                "postingDisabledReason": null,
                "notice": null
            }
        },
        "members": []
    }))
    .expect("a withdrawn community sample")
}

fn ev(name: &str, e: MembershipEvent) -> Sample {
    (
        format!("membership.{name}"),
        SubscriptionEvent::Membership(e),
    )
}

pub fn samples() -> Vec<Sample> {
    let mut all = joining();
    all.extend(moderation());
    all.extend(roles_and_onboarding());
    all
}

fn joining() -> Vec<Sample> {
    vec![
        ev(
            "joinRequested",
            MembershipEvent::JoinRequested {
                community: community(),
                pseudonym: pk('e'),
                display_name: text("Eve"),
                has_invite: true,
            },
        ),
        ev(
            "membersRefreshed",
            MembershipEvent::MembersRefreshed {
                community: community(),
            },
        ),
        ev(
            "memberDiscovered",
            MembershipEvent::MemberDiscovered {
                community: community(),
                pseudonym: pk('e'),
                display_name: text("Eve"),
                subkey_index: 17,
            },
        ),
        ev(
            "joinProgress",
            MembershipEvent::JoinProgress {
                community: community(),
                stage: text("slotClaim"),
                status: text("done"),
            },
        ),
        ev(
            "selfJoined",
            MembershipEvent::SelfJoined {
                community: community(),
                name: text("Frag Night"),
            },
        ),
        ev(
            "joined",
            MembershipEvent::Joined {
                community: community(),
                pseudonym: pk('e'),
                display_name: Some(text("Eve")),
                role_ids: vec!["00".repeat(16), "03".repeat(16)],
            },
        ),
        ev(
            "memberCardChanged",
            MembershipEvent::MemberCardChanged {
                community: community(),
                pseudonym: pk('e'),
                display_name: text("Eve"),
                custom_status: Some(text("brb")),
            },
        ),
        ev(
            "left",
            MembershipEvent::Left {
                community: community(),
                pseudonym: pk('e'),
            },
        ),
        ev(
            "forgotten",
            MembershipEvent::Forgotten {
                community: community(),
                posting_disabled_reason: Some(text("You left this community.")),
            },
        ),
    ]
}

fn moderation() -> Vec<Sample> {
    vec![
        ev(
            "removed",
            MembershipEvent::Removed {
                community: community(),
                pseudonym: pk('e'),
            },
        ),
        ev(
            "joinWithdrawn",
            MembershipEvent::JoinWithdrawn {
                community: community(),
                name: "Lan Night".into(),
                reason: rekindle_types::join_refusal::JoinRefusal::InviteUsedUp,
                reason_text: rekindle_types::join_refusal::JoinRefusal::InviteUsedUp
                    .withdrawn_text(),
                op: "11".repeat(32),
                posting_disabled_reason: "Posting is disabled because the join was refused.".into(),
                held: Some(Box::new(withdrawn_community())),
            },
        ),
        ev(
            "kicked",
            MembershipEvent::Kicked {
                community: community(),
                target_pseudonym: pk('e'),
                removed_by: None,
                removed_by_name: None,
                reason: None,
                posting_disabled_reason: None,
            },
        ),
        ev(
            "banned",
            MembershipEvent::Banned {
                community: community(),
                target_pseudonym: pk('e'),
                removed_by: Some(pk('f')),
                removed_by_name: Some("Mod".into()),
                reason: Some(text("spam")),
                posting_disabled_reason: None,
            },
        ),
        ev(
            "unbanned",
            MembershipEvent::Unbanned {
                community: community(),
                target_pseudonym: pk('e'),
            },
        ),
        ev(
            "timedOut",
            MembershipEvent::TimedOut {
                community: community(),
                target_pseudonym: pk('e'),
                duration_seconds: 600,
                reason: Some(text("spamming")),
            },
        ),
        ev(
            "timeoutRemoved",
            MembershipEvent::TimeoutRemoved {
                community: community(),
                target_pseudonym: pk('e'),
            },
        ),
        ev(
            "timeoutStatusChanged",
            MembershipEvent::TimeoutStatusChanged {
                community: community(),
                pseudonym: pk('e'),
                timeout_until: Some(1_760_000_600_000),
            },
        ),
    ]
}

fn roles_and_onboarding() -> Vec<Sample> {
    vec![
        ev(
            "rolesChanged",
            MembershipEvent::RolesChanged {
                community: community(),
                pseudonym: pk('e'),
                role_ids: vec!["00".repeat(16), "03".repeat(16), "07".repeat(16)],
            },
        ),
        ev(
            "onboardingCompleted",
            MembershipEvent::OnboardingCompleted {
                community: community(),
                pseudonym: pk('e'),
                role_ids: vec!["00".repeat(16), "05".repeat(16)],
            },
        ),
        ev(
            "onboardingAnswersSubmitted",
            MembershipEvent::OnboardingAnswersSubmitted {
                community: community(),
                sender_pseudonym: pk('e'),
                answer_count: 3,
            },
        ),
    ]
}
