//! Plan E3.1 F1: role assignment converges across members, and a member
//! without `MANAGE_ROLES` cannot grant one.

use std::time::Duration;

use rekindle_governance_runtime::deps::GovernanceOpStore as _;
use rekindle_ipc::protocol::{community::members, MemberRequest};
use rekindle_ipc::protocol::{CommunityRequest, IpcRequest};
use rekindle_types::governance::GovernanceEntry;
use rekindle_types::subscription_events::{MembershipEvent, SubscriptionEvent};

use crate::community::Community;
use crate::harness::eventually;
use crate::moderation::listed;

/// The role ids node `i` lists for the community.
async fn listed_roles(community: &Community, i: usize) -> Vec<String> {
    community.nodes[i]
        .ok(IpcRequest::Community(CommunityRequest::Members(
            MemberRequest::RoleList(members::RoleList {
                community: community.anchor.clone(),
            }),
        )))
        .await
        .as_array()
        .map_or_default(|roles| {
            roles
                .iter()
                .filter_map(|r| r["id"].as_str().map(str::to_owned))
                .collect()
        })
}

/// The creator makes a role and grants it to a member: the member's store
/// and an observer serve the assignment in their rosters. The grantee
/// holding no `MANAGE_ROLES` is refused when it tries to pass it on.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn role_assign_converges() {
    let community = Community::of(3, 71).await;
    let bea = community.pseudonym(1).await;
    let cat = community.pseudonym(2).await;
    let readers = [
        community.nodes[1].events().await,
        community.nodes[2].events().await,
    ];
    let role = community.nodes[0]
        .ok(IpcRequest::Community(CommunityRequest::Members(
            MemberRequest::RoleCreate(members::RoleCreate {
                community: community.anchor.clone(),
                name: "raiders".into(),
                permissions: 0,
                color: 0x00ff_8800,
                hoist: true,
                mentionable: false,
                self_assignable: false,
                exclusion_group: None,
            }),
        )))
        .await;
    let role_id = role.as_str().expect("a role id").to_owned();
    assert!(
        eventually(&community.sim, Duration::from_secs(60), || async {
            listed(&community, 0, &bea).await.is_some_and(|m| {
                m["moderation"]["roleChanges"]
                    .as_array()
                    .is_some_and(|changes| {
                        changes.iter().any(|change| {
                            change["roleId"].as_str() == Some(role_id.as_str())
                                && change["denied"].is_null()
                        })
                    })
            })
        })
        .await,
        "the creator's roster serves an allowed grant"
    );
    community.nodes[0]
        .ok(IpcRequest::Community(CommunityRequest::Members(
            MemberRequest::RoleAssign(members::RoleAssign {
                community: community.anchor.clone(),
                member_pseudonym: bea.clone(),
                role_id: role_id.clone(),
            }),
        )))
        .await;

    assert!(
        community.holds_role(1, &role_id).await,
        "the member's store learns its role"
    );
    assert!(
        eventually(&community.sim, Duration::from_secs(60), || async {
            listed_roles(&community, 1).await.contains(&role_id)
        })
        .await,
        "the member's role list converges"
    );

    for (reader_index, events) in readers.iter().enumerate() {
        let reader = reader_index + 1;
        assert!(
            eventually(&community.sim, Duration::from_secs(60), || async {
                events.any(|event| matches!(
                    event,
                    SubscriptionEvent::Membership(MembershipEvent::RolesChanged {
                        community: id, pseudonym, role_ids
                    }) if id == &community.anchor && pseudonym == &bea && role_ids.contains(&role_id)
                )) && roster_has_role(&community, reader, &bea, &role_id).await == Some(true)
            })
            .await,
            "Host {reader} serves Bea's assigned role"
        );
        assert!(has_grant_op(&community, reader, &bea, &role_id).await);
    }

    assert!(
        eventually(&community.sim, Duration::from_secs(60), || async {
            listed(&community, 1, &cat).await.is_some()
        })
        .await,
        "Bea sees Cat before trying to grant the role"
    );
    let refused = community.nodes[1]
        .call(IpcRequest::Community(CommunityRequest::Members(
            MemberRequest::RoleAssign(members::RoleAssign {
                community: community.anchor.clone(),
                member_pseudonym: cat.clone(),
                role_id: role_id.clone(),
            }),
        )))
        .await
        .expect_err("a member without MANAGE_ROLES is refused");
    assert_eq!(refused.code, 403, "{}", refused.message);
    assert!(
        refused.message.contains("Manage Roles"),
        "{}",
        refused.message
    );
    community.sim.quiesce().await;
    for reader in 0..3 {
        assert!(
            roster_has_role(&community, reader, &cat, &role_id).await == Some(false),
            "Host {reader} never serves the refused grant"
        );
        assert!(
            !has_grant_op(&community, reader, &cat, &role_id).await,
            "Host {reader} never holds a signed op for the refused grant"
        );
    }

    community.nodes[0]
        .ok(IpcRequest::Community(CommunityRequest::Members(
            MemberRequest::RoleUnassign(members::RoleUnassign {
                community: community.anchor.clone(),
                member_pseudonym: bea.clone(),
                role_id: role_id.clone(),
            }),
        )))
        .await;
    for reader in [1, 2] {
        assert!(
            eventually(&community.sim, Duration::from_secs(60), || async {
                roster_has_role(&community, reader, &bea, &role_id).await == Some(false)
            })
            .await,
            "Host {reader} removes Bea's role from its roster"
        );
    }
}

async fn roster_has_role(
    community: &Community,
    reader: usize,
    member: &str,
    role: &str,
) -> Option<bool> {
    let row = listed(community, reader, member).await?;
    let ids = row["roleIds"].as_array().expect("served role ids");
    Some(ids.iter().any(|id| id.as_str() == Some(role)))
}

async fn has_grant_op(community: &Community, reader: usize, member: &str, role: &str) -> bool {
    community.nodes[reader]
        .host
        .governance()
        .governance_ops(&community.anchor)
        .await
        .expect("the community's op DAG")
        .iter()
        .any(|op| {
            let decoded =
                rekindle_codec::governance_op::decode_op(&op.encoded).expect("a stored op");
            matches!(
                decoded.op.body,
                GovernanceEntry::RoleAssignment { target, role_id }
                    if target.to_hex() == member && role_id.to_hex() == role
            )
        })
}
