//! The member management: roles and their assignment, kicks, bans, timeouts, member blocks, automod and mod reports (plan E3.1), carried as `CommunityRequest::Members`.

use rekindle_types::display::RoleDisplay;
use rekindle_types::dto::community::{AutoModRuleView, CommunityBanView, ModReportView};

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// List all roles in a community.
    #[derive(Debug)]
    RoleList { community: String },
    "RoleList", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<RoleDisplay>
}

request! {
    /// Create a new role.
    RoleCreate {
        community: String,
        name: String,
        permissions: u64,
        color: u32,
        /// Members with it are listed in their own sidebar group.
        hoist: bool,
        /// `@role` reaches everyone holding it.
        mentionable: bool,
        /// Members may take it themselves.
        self_assignable: bool,
        /// At most one role of a group per member (architecture §19.4).
        exclusion_group: Option<String>,
    },
    "RoleCreate", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => String
}

request! {
    /// Update a role's properties.
    RoleUpdate {
        community: String,
        role_id: String,
        name: Option<String>,
        permissions: Option<u64>,
        color: Option<u32>,
        position: Option<u32>,
        hoist: Option<bool>,
        mentionable: Option<bool>,
        self_assignable: Option<bool>,
        exclusion_group: rekindle_types::governance::ExclusionGroupEdit,
    },
    "RoleUpdate", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Delete a role.
    #[derive(Debug)]
    RoleDelete { community: String, role_id: String },
    "RoleDelete", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Assign a role to a member.
    #[derive(Debug)]
    RoleAssign {
        community: String,
        member_pseudonym: String,
        role_id: String,
    },
    "RoleAssign", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// Remove a role from a member.
    #[derive(Debug)]
    RoleUnassign {
        community: String,
        member_pseudonym: String,
        role_id: String,
    },
    "RoleUnassign", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// Take a self-assignable role ourselves.
    #[derive(Debug)]
    RoleSelfAssign { community: String, role_id: String },
    "RoleSelfAssign", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Drop a self-assignable role we hold.
    #[derive(Debug)]
    RoleSelfUnassign { community: String, role_id: String },
    "RoleSelfUnassign", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Kick a member (sync gossip broadcast).
    Kick {
        community: String,
        target_pseudonym: String,
        /// Why, shown to the removed member (the `MemberRemoved` op's
        /// `reason`, A/B R5-2).
        reason: Option<String>,
    },
    "Kick", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// Ban a member (persist to governance + gossip broadcast).
    Ban {
        community: String,
        target_pseudonym: String,
        reason: Option<String>,
    },
    "Ban", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// Unban a member.
    #[derive(Debug)]
    Unban {
        community: String,
        target_pseudonym: String,
    },
    "Unban", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// Block a member in this community, by the pseudonym they post under
    /// there (D26): our ingest gate drops their posts. Only we see it.
    #[derive(Debug)]
    MemberBlock {
        community: String,
        target_pseudonym: String,
    },
    "MemberBlock", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// Lift a community block.
    #[derive(Debug)]
    MemberUnblock {
        community: String,
        target_pseudonym: String,
    },
    "MemberUnblock", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

request! {
    /// The pseudonyms we block in a community, newest first.
    #[derive(Debug)]
    MemberBlockList { community: String },
    "MemberBlockList", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<String>
}

request! {
    /// Timeout a member for a duration.
    Timeout {
        community: String,
        target_pseudonym: String,
        duration_seconds: u64,
        reason: Option<String>,
    },
    "Timeout", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// Lift a member's timeout early.
    #[derive(Debug)]
    TimeoutRemove {
        community: String,
        target_pseudonym: String,
    },
    "TimeoutRemove", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// List all active bans in a community.
    #[derive(Debug)]
    BanList { community: String },
    "BanList", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<CommunityBanView>
}

request! {
    /// The community's enabled automod rules.
    #[derive(Debug)]
    AutomodRules { community: String },
    "AutomodRules", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<AutoModRuleView>
}

request! {
    /// Create a rule (no `rule_id`) or replace one; answered with its id.
    AutomodRuleSet {
        community: String,
        rule_id: Option<String>,
        name: String,
        enabled: bool,
        keywords: Vec<String>,
        regex_patterns: Vec<String>,
        action: rekindle_types::governance::AutoModAction,
    },
    "AutomodRuleSet", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => String
}

request! {
    /// Turn a rule off for good.
    #[derive(Debug)]
    AutomodRuleDelete { community: String, rule_id: String },
    "AutomodRuleDelete", Write, Authenticated, Some(AgentCapability::ModerationWrite)
        => ()
}

request! {
    /// The community's moderator queue (`MANAGE_MESSAGES`).
    #[derive(Debug)]
    ModReportList { community: String },
    "ModReportList", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<ModReportView>
}

// A role's name and group, a moderator's reason, and the words an automod rule
// was written to catch.
redacted!(
    RoleCreate { community, permissions, color, hoist, mentionable, self_assignable; name, exclusion_group },
    RoleUpdate { community, role_id, permissions, color, position, hoist, mentionable, self_assignable; name },
    Kick { community, target_pseudonym; reason },
    Ban { community, target_pseudonym; reason },
    Timeout { community, target_pseudonym, duration_seconds; reason },
    AutomodRuleSet { community, rule_id, enabled, action; name, keywords, regex_patterns },
);

domain! {
    /// A member management request.
    MemberRequest in Community::Members {
        RoleList,
        RoleCreate,
        RoleUpdate,
        RoleDelete,
        RoleAssign,
        RoleUnassign,
        RoleSelfAssign,
        RoleSelfUnassign,
        Kick,
        Ban,
        Unban,
        MemberBlock,
        MemberUnblock,
        MemberBlockList,
        Timeout,
        TimeoutRemove,
        BanList,
        AutomodRules,
        AutomodRuleSet,
        AutomodRuleDelete,
        ModReportList,
    }
}
