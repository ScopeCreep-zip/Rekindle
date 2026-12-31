//! Golden samples for the community DTOs: the audit entry, a role, a ban and
//! an invite.

use rekindle_types::dto::community::{
    CommunityAuditEntry, CommunityBanView, CommunityInviteCreated, CommunityInviteView,
    CommunityRoleView, RoleTagColours,
};
use serde_json::Value;

use super::{pk, to};

pub(super) fn samples(add: &mut impl FnMut(&str, Value)) {
    add(
        "community.auditEntry",
        to(CommunityAuditEntry {
            action: "member_banned".into(),
            actor_pseudonym: pk('a'),
            actor_name: "aaaa aaaa".into(),
            target: Some(pk('b')),
            target_name: Some("Bea".into()),
            details: Some("spam".into()),
            timestamp: 7,
        }),
    );
    add(
        "community.roleView",
        to(CommunityRoleView {
            id: "ff".repeat(16),
            name: "Owner".into(),
            color: 0xc1_7c_17,
            tag_colours: RoleTagColours {
                dark: 0xc1_7c_17,
                light: 0x99_61_12,
            },
            permissions: rekindle_types::permissions::ADMINISTRATOR.to_string(),
            position: u32::MAX,
            position_label: "Always first".into(),
            hoist: true,
            mentionable: false,
            self_assignable: false,
            exclusion_group: None,
        }),
    );
    add(
        "community.banView",
        to(CommunityBanView {
            pseudonym_key: pk('b'),
            display_name: "Bea".into(),
        }),
    );
    add(
        "community.inviteCreated",
        to(CommunityInviteCreated {
            invite_id: "0a".repeat(16),
            code_hash: "ab".repeat(32),
            url: "rekindle://invite/VLD0:g/VLD0:s/0b0b".into(),
            expires_at: Some(1_700_604_800),
        }),
    );
    add(
        "community.inviteView.ours",
        to(CommunityInviteView {
            invite_id: "0a".repeat(16),
            code_hash: "ab".repeat(32),
            created_by: pk('a'),
            max_uses: 5,
            uses: 2,
            expires_at: None,
            created_at: Some(1_700_000_000_000),
            url: Some("rekindle://invite/VLD0:g/VLD0:s/0b0b".into()),
            fingerprint: "ab12".repeat(16),
            inbox_jammed: false,
        }),
    );
}
