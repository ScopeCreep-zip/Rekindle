//! The two online ring members must reach each other during unlock.

use std::time::Duration;

use rekindle_codec::member_record::{routes::decode_member_routes, RecordScope};
use rekindle_governance::device_judge::{judge_key, KeyJudgement, KeyRefusal};
use rekindle_governance_runtime::device_signer::own_op_record;
use rekindle_governance_runtime::unlock_barrier::BarrierPhase;
use rekindle_governance_runtime::GovernanceRuntimeDeps as _;
use rekindle_ipc::protocol::IpcRequest;
use rekindle_netsim::Fault;
use rekindle_presence::community::REREAD_BACKOFF_MIN;
use rekindle_records::port::RouteClass;
use rekindle_transport::operations::direct::CALL_DEADLINE;
use rekindle_types::dht_layout::member_record::{BEAT, CARD, GOV_HEAD, ROUTES};
use rekindle_types::id::PseudonymKey;
use rekindle_types::intent::IntentProof;

use super::{community_key, wait_for_review, LIMIT};
use crate::data_root;
use crate::devices::unlock;
use crate::equivocation::{create_role, shows};
use crate::harness::{eventually, Community};

const ARI: usize = 0;
const DEE: usize = 1;
const COPY: usize = 2;

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn two_restarts_release_the_unlock_barriers_with_a_fresh_inert_device() {
    let mut community = Community::create(3, 7034).await;
    community.join(DEE).await;
    retire_and_re_enrol_original(&mut community).await;
    let record = own_record(&community, ARI);
    let dee_record = own_record(&community, DEE);
    let inert = community_key(&community, ARI);
    let author = community.nodes[ARI]
        .host
        .governance()
        .my_pseudonym(&community.anchor)
        .unwrap();
    wait_for_inert_binding(&community, &author, &inert).await;

    // Give the inert key an old M/6 through a normal unlock while Dee is
    // still reachable, then terminate both processes and their old routes.
    community.nodes[ARI].ok(IpcRequest::Lock).await;
    unlock(&community, ARI).await;
    assert!(
        eventually(&community.sim, LIMIT, || async {
            phase(&community, ARI) == BarrierPhase::Passed
                && community.sim.network_get(&record, ROUTES).is_some()
        })
        .await,
        "the previous unlock advertised the inert key's route"
    );
    let old_head = community.sim.network_get(&record, GOV_HEAD).unwrap();

    // Netsim restarts its allocation counters. Rotate Dee's route before
    // shutdown so the first allocation after restart cannot reuse its id.
    let dee_routes = &community.nodes[DEE].routes;
    let old_dee = dee_routes.own_blob(RouteClass::General).unwrap();
    dee_routes.replace_own_class(RouteClass::General);
    let dee_author = community.nodes[DEE]
        .host
        .governance()
        .my_pseudonym(&community.anchor)
        .unwrap();
    assert!(
        eventually(&community.sim, LIMIT, || async {
            dee_routes
                .own_blob(RouteClass::General)
                .is_some_and(|route| {
                    route != old_dee
                        && network_route(&community, &dee_record, &dee_author) == Some(route)
                })
        })
        .await,
        "Dee advertises a route from before the restart"
    );
    let records = [(ARI, &record, &author), (DEE, &dee_record, &dee_author)];
    let stale = records.map(|(_, key, signer)| {
        network_route(&community, key, signer).expect("the old process published M/6")
    });
    restart_ring(&mut community).await;
    // Allow the first D8 re-read window and several bounded frontier
    // rounds, including DHT/watch delivery during unlock.
    assert!(
        eventually(
            &community.sim,
            REREAD_BACKOFF_MIN + CALL_DEADLINE * 10,
            || async {
                [ARI, DEE]
                    .into_iter()
                    .all(|node| phase(&community, node) == BarrierPhase::Passed)
            }
        )
        .await,
        "both online ring peers must pass over their restarted member routes"
    );
    for ((node, key, signer), previous) in records.into_iter().zip(stale) {
        let current = community.nodes[node]
            .routes
            .own_blob(RouteClass::General)
            .unwrap();
        assert_ne!(current, previous, "the pre-restart route is dead");
        assert!(!community.sim.route_blobs(node).contains(&previous));
        assert_eq!(network_route(&community, key, signer), Some(current));
    }
    assert_eq!(community_key(&community, ARI), inert);
    assert_eq!(community.sim.network_get(&record, GOV_HEAD), Some(old_head));
    for subkey in [CARD, BEAT] {
        assert!(community.sim.network_get(&record, subkey).is_none());
    }
    assert!(community.nodes[DEE]
        .host
        .governance()
        .netsim_call_member_record(&community.anchor, &record, &[0])
        .await
        .is_err());
}

async fn wait_for_inert_binding(community: &Community, author: &PseudonymKey, key: &[u8; 32]) {
    assert!(
        eventually(&community.sim, LIMIT, || async {
            community.nodes[DEE]
                .host
                .governance()
                .governance_state(&community.anchor)
                .is_some_and(|state| {
                    state.devices.member(author).is_some_and(|devices| {
                        judge_key(
                            devices,
                            author,
                            &community.anchor,
                            &state.members[author].member_record,
                            key,
                            u64::MAX,
                        ) == KeyJudgement::Refused(KeyRefusal::NeedsReadmit)
                    })
                })
        })
        .await,
        "Dee holds Ari's replacement binding and it still requires rule 7 readmission"
    );
}

async fn retire_and_re_enrol_original(community: &mut Community) {
    assert!(
        eventually(&community.sim, LIMIT, || async {
            community.nodes[ARI]
                .host
                .governance()
                .governance_state(&community.anchor)
                .is_some_and(|state| state.members.len() == 2)
        })
        .await,
        "Ari knows Dee before the snapshot"
    );
    community.nodes[ARI].ok(IpcRequest::Lock).await;
    let backup = data_root::snapshot(&community.sim, &community.nodes[ARI]);
    unlock(community, ARI).await;
    create_role(community, ARI, "after the snapshot").await;
    assert!(
        eventually(&community.sim, LIMIT, || shows(
            community,
            DEE,
            "after the snapshot"
        ))
        .await
    );

    // The restored copy's first re-enrolment retires the original's key.
    community.nodes[COPY].ok(IpcRequest::Lock).await;
    data_root::restore(&community.sim, &community.nodes[COPY], &backup);
    let mut copy = community
        .nodes
        .remove(COPY)
        .restart(&community.sim, Duration::from_secs(1))
        .await;
    copy.public_key.clone_from(&community.nodes[ARI].public_key);
    community.nodes.push(copy);
    unlock(community, COPY).await;
    let answer = commit_review(community, COPY).await;
    assert!(answer["reEnrolled"][0].get("error").is_none(), "{answer:?}");
    wait_for_review(community, ARI).await;
    community.nodes[COPY].ok(IpcRequest::Lock).await;
    community.sim.fault(Fault::OutsideDead {
        node: COPY,
        class: RouteClass::General,
    });

    // Approve the original's re-enrolment while Dee cannot answer. Her
    // answer releases the real, persisted hold and lands the inert carrier.
    let retired = community_key(community, ARI);
    community.nodes[ARI].ok(IpcRequest::Lock).await;
    block_answers(community, DEE, true);
    unlock(community, ARI).await;
    let answer = commit_review(community, ARI).await;
    assert!(
        answer["reEnrolled"][0]["heldOpId"].is_string(),
        "{answer:?}"
    );
    assert_eq!(community_key(community, ARI), retired);
    block_answers(community, DEE, false);
    assert!(
        eventually(&community.sim, LIMIT, || async {
            phase(community, ARI) == BarrierPhase::Passed
                && community_key(community, ARI) != retired
                && community.nodes[ARI]
                    .host
                    .governance()
                    .unlock_barrier(&community.anchor)
                    .view()
                    .is_none()
        })
        .await,
        "one verified answer releases the held re-enrolment"
    );
}

async fn restart_ring(community: &mut Community) {
    let dee = community.nodes.remove(DEE);
    let ari = community.nodes.remove(ARI);
    let down = Duration::from_secs(1);
    let (ari, dee) = tokio::join!(
        ari.restart(&community.sim, down),
        dee.restart(&community.sim, down)
    );
    community.nodes.insert(ARI, ari);
    community.nodes.insert(DEE, dee);
    // Force both real unlocks to enter CatchingUp, then leave the two
    // peers online. Only the frontier RPCs can supply the missing answers.
    block_answers(community, ARI, true);
    block_answers(community, DEE, true);
    tokio::join!(unlock(community, ARI), unlock(community, DEE));
    for node in [ARI, DEE] {
        assert_eq!(phase(community, node), BarrierPhase::CatchingUp);
        block_answers(community, node, false);
    }
}

fn own_record(community: &Community, node: usize) -> String {
    let governance = community.nodes[node].host.governance();
    let state = governance.governance_state(&community.anchor).unwrap();
    own_op_record(&governance, &community.anchor, &state).unwrap()
}

fn phase(community: &Community, node: usize) -> BarrierPhase {
    community.nodes[node]
        .host
        .governance()
        .unlock_barrier(&community.anchor)
        .phase()
}

fn block_answers(community: &Community, node: usize, unanswered: bool) {
    community.sim.fault(Fault::Unanswered { node, unanswered });
}

async fn commit_review(community: &Community, node: usize) -> serde_json::Value {
    let held = wait_for_review(community, node).await;
    community.nodes[node]
        .ok(IpcRequest::IntentCommit {
            intent_id: held.review.intent_id,
            proof: IntentProof::Acknowledged,
        })
        .await
}

fn network_route(community: &Community, record: &str, signer: &PseudonymKey) -> Option<Vec<u8>> {
    let value = community.sim.network_get(record, ROUTES)?;
    let at = RecordScope {
        community_id: &community.anchor,
        member_record: record,
    };
    let routes = decode_member_routes(&value.data, at, &signer.0).ok()?;
    Some(routes.general)
}
