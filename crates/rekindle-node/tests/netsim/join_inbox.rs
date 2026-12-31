//! Durable join discovery through the inviter's watched inbox.

use std::time::Duration;

use rekindle_ipc::protocol::{
    community::lifecycle, CommunityRequest, IpcRequest, LifecycleRequest,
};
use rekindle_netsim::{Fault, Records, Writes, RELEASES_PEER_ROUTE};
use rekindle_records::port::{OpenIntent, RouteClass};
use rekindle_types::dht_layout::join_inbox::{OPENED, OWNER_SUBKEY, OWNER_SUBKEY_COUNT};
use rekindle_types::invite::JoinInboxCapability;

use crate::community::Community;
use crate::harness::eventually;

const LIMIT: Duration = Duration::from_secs(180);

async fn join(community: &Community, node: usize, invite: String) {
    community.nodes[node]
        .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityJoin(lifecycle::CommunityJoin {
                invite,
                display_name: None,
            }),
        )))
        .await;
}

async fn lists_joiner(community: &Community, pseudonym: &str) -> bool {
    let response = community.nodes[0]
        .call(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityMembers(lifecycle::CommunityMembers {
                anchor: community.anchor.clone(),
            }),
        )))
        .await;
    response
        .ok()
        .and_then(|v| v.as_array().cloned())
        .is_some_and(|rows| {
            rows.iter()
                .any(|row| row["pseudonymKey"].as_str() == Some(pseudonym))
        })
}

async fn contains(community: &Community, pseudonym: &str) -> bool {
    eventually(&community.sim, LIMIT, || lists_joiner(community, pseudonym)).await
}

async fn holds_key(community: &Community, node: usize) -> bool {
    eventually(&community.sim, LIMIT, || async {
        let held = community.mek_list(node).await;
        !(held.is_null()
            || held.as_array().is_some_and(Vec::is_empty)
            || held.as_object().is_some_and(serde_json::Map::is_empty))
    })
    .await
}

async fn bootstrap_rows(community: &Community, node: usize) -> usize {
    let joiner = &community.nodes[node];
    let owner = joiner.public_key.clone().unwrap();
    let stream = format!("bootstrap:{}", community.anchor);
    joiner
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            Ok(
                rekindle_db::repo::outbox::prefix_rows(conn, &owner, &stream)?
                    .iter()
                    .filter(|row| row.stream == stream)
                    .count(),
            )
        })
        .await
        .unwrap()
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn join_inbox_nobody_online() {
    let mut community = Community::create(4, 7930).await;
    let link = community.invite().await;
    community.nodes[0]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    community.sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 1000,
    });
    join(&community, 1, link).await;
    assert_eq!(
        bootstrap_rows(&community, 1).await,
        1,
        "bootstrap is queued"
    );
    let joiner = community.pseudonym(1).await;
    // The DHT row needs a delivery attempt while its writer is unlocked.
    tokio::time::sleep(Duration::from_secs(180)).await;
    community.nodes[1]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;

    crate::devices::unlock(&community, 0).await;
    assert!(
        contains(&community, &joiner).await,
        "the inviter merges with the joiner still locked"
    );
    community.nodes[0]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;

    crate::devices::unlock(&community, 1).await;
    assert!(
        holds_key(&community, 1).await,
        "the key drop reaches the joiner with the inviter still locked"
    );
    assert_eq!(
        bootstrap_rows(&community, 1).await,
        0,
        "catch-up completes the join and removes its bootstrap retry"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn join_inbox_route_dead() {
    let mut community = Community::create(4, 7931).await;
    let link = community.invite().await;
    community.sim.quiesce().await;
    let (inviter, joiner) = (community.nodes[0].index, community.nodes[1].index);
    let releases = || {
        community
            .sim
            .trace()
            .of(joiner)
            .filter(|event| *event == RELEASES_PEER_ROUTE)
            .count()
    };
    let before = releases();
    community.sim.fault(Fault::CallStalls {
        node: inviter,
        stall: Some(Duration::from_hours(24)),
    });
    community.sim.fault(Fault::RemoteTestLost {
        importer: joiner,
        owner: inviter,
        class: RouteClass::General,
    });
    join(&community, 1, link).await;
    assert!(
        eventually(&community.sim, LIMIT, || std::future::ready(
            releases() > before
        ))
        .await,
        "the joiner retires the unavailable inviter route"
    );
    assert!(contains(&community, &community.pseudonym(1).await).await);
    assert!(holds_key(&community, 1).await);
}

/// The joiner's bootstrap call is lost (calls to the inviter stall past
/// their deadline) while its announce reaches the inviter by gossip: the
/// inviter merges the join, the invite's one use is spent and its inbox
/// retires before the joiner's locator lands. The merge queues the key
/// (plan E3.2 D16, RV2d), so the joiner holds it.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_joiner_merged_by_gossip_gets_its_key_when_the_bootstrap_call_is_lost() {
    let mut community = Community::create(4, 7937).await;
    let link = community.invite().await;
    community.sim.quiesce().await;
    community.sim.fault(Fault::CallStalls {
        node: community.nodes[0].index,
        stall: Some(Duration::from_hours(24)),
    });
    join(&community, 1, link).await;
    assert!(
        contains(&community, &community.pseudonym(1).await).await,
        "the inviter merges the join"
    );
    assert!(
        holds_key(&community, 1).await,
        "the key reaches a joiner the inviter merged by gossip"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn join_inbox_concurrent() {
    let mut community = Community::create(6, 7932).await;
    let link = community.invite_for(5).await;
    for node in 1..6 {
        community.sim.fault(Fault::DropFrom {
            node,
            per_mille: 1000,
        });
    }
    futures::future::join_all((1..6).map(|node| join(&community, node, link.clone()))).await;
    for node in 1..6 {
        assert!(
            contains(&community, &community.pseudonym(node).await).await,
            "joiner {node} was not discovered"
        );
    }
}

pub(super) async fn inbox_capability(community: &Community, url: &str) -> JoinInboxCapability {
    use base64::Engine as _;
    use rekindle_types::invite::{InviteLink, InviteSecrets};
    let link = InviteLink::parse(url).expect("minted invite link");
    let deps = community.nodes[0].host.governance();
    let value = rekindle_governance_runtime::invite_secrets::fetch_invite_secrets(
        &deps,
        link.secrets_record_key.as_str(),
    )
    .await
    .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(value)
        .unwrap();
    let secrets =
        rekindle_secrets::invite::decrypt_invite_secrets(link.invite_code.as_str(), &bytes)
            .unwrap();
    serde_json::from_slice::<InviteSecrets>(&secrets)
        .unwrap()
        .join_inbox
        .unwrap()
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn invite_issuance_settles_first_offline_inbox_and_secrets_writes() {
    use rekindle_types::invite::InviteLink;

    let mut community = Community::create(2, 7943).await;
    for (subkey, record) in [
        (OWNER_SUBKEY, Records::CreatedSmpl(OWNER_SUBKEY_COUNT)),
        (0, Records::CreatedDflt(1)),
    ] {
        community.sim.fault(Fault::WriteTryAgainOnce {
            node: 0,
            of: Writes::Subkey {
                subkey,
                record: Some(record),
            },
        });
    }
    let link = community.invite().await;
    let inbox = inbox_capability(&community, &link).await.record_key;
    let invite = InviteLink::parse(&link).expect("the issued invite");
    let secrets = invite.secrets_record_key.as_str();
    let held = crate::logs::warned("initial record write held");
    for (key, subkey) in [(inbox.as_str(), OWNER_SUBKEY), (secrets, 0)] {
        assert!(
            held.iter().any(|line| line.contains(key)),
            "{key} was held after the first Offline set"
        );
        assert!(community.sim.app_sets_at(0, key, subkey) >= 2);
        assert!(community.sim.network_get(key, subkey).is_some());
    }
    assert_eq!(
        community
            .sim
            .network_get(&inbox, OWNER_SUBKEY)
            .unwrap()
            .data,
        OPENED
    );
    community.join_with(1, link).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn join_inbox_jammed_preserves_live_join() {
    use rekindle_governance_runtime::GovernanceRuntimeDeps as _;

    let mut community = Community::create(4, 7935).await;
    let link = community.invite_for(2).await;
    let capability = inbox_capability(&community, &link).await;
    let minter = community.nodes[0].index;
    let holder = &community.nodes[2];
    let pool = holder.host.governance().record_port().unwrap();
    let lease = pool
        .acquire(
            &capability.record_key,
            Some(&capability.writer),
            OpenIntent::Check,
        )
        .await
        .unwrap();
    community.sim.fault(Fault::MinSeqnum {
        node: holder.index,
        key: capability.record_key.clone(),
        min_seqnum: Some(u32::MAX - 1),
    });
    for slot in rekindle_types::dht_layout::join_inbox::slots(capability.slots) {
        pool.set(lease, slot, vec![0], None)
            .await
            .unwrap()
            .require_stored(slot)
            .unwrap();
    }
    pool.release(lease).await;

    let list = || {
        community.nodes[0].ok(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::InviteList(lifecycle::InviteList {
                community: community.anchor.clone(),
            }),
        )))
    };
    assert!(
        eventually(&community.sim, LIMIT, || async {
            list().await[0]["inboxJammed"] == true
        })
        .await
    );
    assert_eq!(list().await[0]["url"], link);
    assert!(community
        .sim
        .watch_requested(minter, &capability.record_key));
    join(&community, 1, link).await;
    assert!(contains(&community, &community.pseudonym(1).await).await);
    assert!(holds_key(&community, 1).await);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn join_inbox_flood_coalesces_slot_changes() {
    use rekindle_governance_runtime::GovernanceRuntimeDeps as _;

    let mut community = Community::create(4, 7936).await;
    let link = community.invite_for(2).await;
    let capability = inbox_capability(&community, &link).await;
    let minter = community.nodes[0].index;
    let gets = || community.sim.app_gets(minter, &capability.record_key);
    assert!(
        eventually(&community.sim, LIMIT, || async {
            gets() >= u64::from(capability.slots)
        })
        .await
    );
    let baseline = gets();

    let pool = community.nodes[2].host.governance().record_port().unwrap();
    let lease = pool
        .acquire(
            &capability.record_key,
            Some(&capability.writer),
            OpenIntent::Check,
        )
        .await
        .unwrap();
    let slot = rekindle_types::dht_layout::join_inbox::slots(capability.slots)
        .next()
        .unwrap();
    for byte in 0..12 {
        pool.set(lease, slot, vec![byte], None)
            .await
            .unwrap()
            .require_stored(slot)
            .unwrap();
    }
    pool.release(lease).await;
    assert!(
        gets() - baseline <= u64::from(capability.slots),
        "repeated changes fit into one bounded read batch"
    );

    community.sim.fault(Fault::DropFrom {
        node: community.nodes[1].index,
        per_mille: 1000,
    });
    join(&community, 1, link).await;
    assert!(contains(&community, &community.pseudonym(1).await).await);
    assert!(holds_key(&community, 1).await);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn join_inbox_arm_race_uses_the_bootstrap_row() {
    let mut community = Community::create(4, 7933).await;
    let link = community.invite().await;
    let inbox = inbox_capability(&community, &link).await.record_key;
    community.nodes[0]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    community.sim.fault(Fault::WatchDeath {
        node: 0,
        key: inbox.clone(),
    });
    community.sim.pause_watch_placement(0, &inbox);
    crate::devices::unlock(&community, 0).await;
    assert!(
        eventually(&community.sim, LIMIT, || async {
            community.sim.watch_requested(0, &inbox)
        })
        .await,
        "the watch request reached the local node"
    );
    // Let the initial catch-up read finish before another node writes.
    tokio::time::sleep(Duration::from_secs(10)).await;

    community.sim.fault(Fault::CallHangs {
        node: 0,
        hangs: true,
    });
    // Keep gossip out of this scenario while allowing the bootstrap
    // retry to resume independently. A watch report would bypass it too.
    community.sim.fault(Fault::SendHangs {
        node: 0,
        hangs: true,
    });
    community.sim.fault(Fault::DropValueChanges {
        node: 0,
        key: inbox.clone(),
        drop: true,
    });
    join(&community, 1, link).await;
    let member = community.pseudonym(1).await;
    let slot = rekindle_types::dht_layout::join_inbox::slots(1)
        .next()
        .unwrap();
    assert!(
        eventually(&community.sim, LIMIT, || async {
            community.sim.network_get(&inbox, slot).is_some()
        })
        .await,
        "the joiner submitted its locator during the watch placement delay"
    );
    assert!(
        !lists_joiner(&community, &member).await,
        "remote watch is still delayed"
    );
    community.sim.fault(Fault::CallHangs {
        node: 0,
        hangs: false,
    });
    assert!(
        contains(&community, &member).await,
        "bootstrap retry delivered the join"
    );
    assert!(
        eventually(&community.sim, LIMIT, || async {
            !crate::logs::logged(1, &["bootstrap exchange answered: the join is known"]).is_empty()
        })
        .await,
        "the queued bootstrap exchange was answered"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn join_inbox_retired_after_its_invite_is_revoked() {
    let community = Community::create(4, 7934).await;
    let invite = community.nodes[0]
        .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::InviteCreate(lifecycle::InviteCreate {
                community: community.anchor.clone(),
                max_uses: 2,
                expires_seconds: None,
            }),
        )))
        .await;
    let link = invite["url"].as_str().unwrap();
    let inbox = inbox_capability(&community, link).await.record_key;
    assert!(community.sim.watch_requested(0, &inbox));
    community.nodes[0]
        .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::InviteRevoke(lifecycle::InviteRevoke {
                community: community.anchor.clone(),
                invite_code: invite["inviteId"].as_str().unwrap().to_owned(),
            }),
        )))
        .await;
    assert!(
        eventually(&community.sim, LIMIT, || async {
            !community.sim.watch_requested(0, &inbox)
        })
        .await,
        "the revoke retires the inbox's session lease"
    );
}
