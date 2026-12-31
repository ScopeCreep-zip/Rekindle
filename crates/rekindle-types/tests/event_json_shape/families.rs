//! Every family of events: its tag and the variants it must have samples of.

use crate::{
    call, channel, crypto, friend, governance, group_dm, intent, membership, network, notification,
    presence, social, system, transfer, typing, voice, workspace,
};

/// One family: its serde tag, its variant names, and the nested-enum
/// variant names its fields can carry.
pub struct Family {
    pub tag: &'static str,
    pub names: &'static [&'static str],
    pub nested: &'static [&'static str],
}

const INTENT_PENDING_NAMES: &[&str] = &["intentPending"];
const HELD_REVIEWS_NAMES: &[&str] = &["heldReviews"];
const INTENT_SETTLED_NAMES: &[&str] = &["intentSettled"];

pub const FAMILIES: &[Family] = &[
    Family {
        tag: "channelMessage",
        names: channel::NAMES,
        nested: &[],
    },
    Family {
        tag: "groupDm",
        names: group_dm::NAMES,
        nested: &[],
    },
    Family {
        tag: "typing",
        names: typing::NAMES,
        nested: typing::NESTED,
    },
    Family {
        tag: "presence",
        names: presence::NAMES,
        nested: presence::NESTED,
    },
    Family {
        tag: "membership",
        names: membership::NAMES,
        nested: &[],
    },
    Family {
        tag: "friend",
        names: friend::NAMES,
        nested: &[],
    },
    Family {
        tag: "crypto",
        names: crypto::NAMES,
        nested: crypto::NESTED,
    },
    Family {
        tag: "voice",
        names: voice::NAMES,
        nested: voice::NESTED,
    },
    Family {
        tag: "governance",
        names: governance::NAMES,
        nested: &[],
    },
    Family {
        tag: "social",
        names: social::NAMES,
        nested: social::NESTED,
    },
    Family {
        tag: "call",
        names: call::NAMES,
        nested: &[],
    },
    Family {
        tag: "notification",
        names: notification::NAMES,
        nested: &[],
    },
    Family {
        tag: "network",
        names: network::NAMES,
        nested: network::NESTED,
    },
    Family {
        tag: "system",
        names: system::NAMES,
        nested: &[],
    },
    Family {
        tag: "transfer",
        names: transfer::NAMES,
        nested: transfer::NESTED,
    },
    Family {
        tag: "unreadChanged",
        names: workspace::UNREAD_NAMES,
        nested: workspace::UNREAD_NESTED,
    },
    Family {
        tag: "workspace",
        names: workspace::NAMES,
        nested: workspace::NESTED,
    },
    Family {
        tag: "intentPending",
        names: INTENT_PENDING_NAMES,
        nested: &[],
    },
    Family {
        tag: "heldReviews",
        names: HELD_REVIEWS_NAMES,
        nested: &[],
    },
    Family {
        tag: "intentSettled",
        names: INTENT_SETTLED_NAMES,
        nested: intent::OUTCOME_NAMES,
    },
];
