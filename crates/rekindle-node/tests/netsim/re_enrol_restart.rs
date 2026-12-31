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
use rekindle_transport::route_trace::blob_tag;
use rekindle_types::dht_layout::member_record::{BEAT, CARD, GOV_HEAD, ROUTES};
use rekindle_types::display_catch_up::PendingGovKind;
use rekindle_types::id::PseudonymKey;
use rekindle_types::intent::IntentProof;
use rekindle_types::subscription_events::{NotificationEvent, SubscriptionEvent};

use super::{community_key, review, wait_for_review, LIMIT};
use crate::community::Community;
use crate::data_root;
use crate::devices::unlock;
use crate::equivocation::{create_role, shows};
use crate::harness::eventually;

const ARI: usize = 0;
const DEE: usize = 1;
const COPY: usize = 2;

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_ring_head_hint_delivers_a_cloned_creators_retirement() {
    let mut community = Community::create(3, 7036).await;
    community.join(DEE).await;
    restore_creator_copy(&mut community).await;
    wait_for_review(&community, COPY).await;
    let old_record = super::wait_for_own_record_watch(&community).await;
    assert!(community
        .sim
        .watched_subkeys(DEE, &old_record)
        .contains(&GOV_HEAD));
    assert_eq!(phase(&community, ARI), BarrierPhase::Passed);
    assert!(review(&community, ARI).is_none());
    let events = community.nodes[ARI].events().await;

    // The copy lands both records, but the original misses the direct
    // DHT notification and no peer gets the copy's carrier gossip.
    community.sim.fault(Fault::DropValueChanges {
        node: ARI,
        key: old_record.clone(),
        drop: true,
    });
    community.sim.fault(Fault::DropFrom {
        node: COPY,
        per_mille: 1000,
    });
    let answer = commit_review(&community, COPY).await;
    assert!(answer["reEnrolled"][0].get("error").is_none(), "{answer:?}");
    assert!(
        eventually(&community.sim, LIMIT, || async {
            community
                .sim
                .network_get(&old_record, GOV_HEAD)
                .is_some_and(|value| {
                    rekindle_codec::capnp_codec::chain::decode_head_value(&value.data)
                        .is_ok_and(|(_, pointer)| pointer.is_some())
                })
        })
        .await,
        "the copy published the retirement locator on the retired record"
    );
    assert!(
        eventually(&community.sim, LIMIT, || async {
            review(&community, ARI).is_some()
        })
        .await,
        "the original raises its review after Dee relays the changed governance head"
    );
    assert!(crate::devices::device_status(&community, ARI, "needsReenrol").await);
    assert_eq!(
        events.matching(|event| matches!(
            event,
            SubscriptionEvent::Notification(NotificationEvent::SystemAlert { title, .. })
                if title == "Signing stopped"
        )),
        1
    );
}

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
    community.nodes[ARI]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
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

    let dee_author = community.nodes[DEE]
        .host
        .governance()
        .my_pseudonym(&community.anchor)
        .unwrap();
    rotate_dees_route(&community, &dee_record, &dee_author).await;
    let records = [(ARI, &record, &author), (DEE, &dee_record, &dee_author)];
    let stale = records.map(|(_, key, signer)| {
        network_route(&community, key, signer).expect("the old process published M/6")
    });
    restart_ring(&mut community).await;
    for node in [ARI, DEE] {
        block_answers(&community, node, false);
    }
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

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn re_enrol_restart_reimports_dees_evicted_member_route() {
    let mut community = Community::create(3, 7035).await;
    community.join(DEE).await;
    let retired = hold_original_re_enrolment(&mut community).await;

    let record = own_record(&community, DEE);
    let author = community.nodes[DEE]
        .host
        .governance()
        .my_pseudonym(&community.anchor)
        .unwrap();
    let old = rotate_dees_route(&community, &record, &author).await;
    let prior = community.sim.network_get(&record, ROUTES).unwrap();
    let timeout_count = ari_timeouts().len();
    let pass_count = ari_ring_passes();
    restart_ring(&mut community).await;

    let sim = &community.sim;
    let ari = &community.nodes[ARI];
    let dee = &community.nodes[DEE];
    let barrier = ari.host.governance().unlock_barrier(&community.anchor);
    assert!(barrier
        .view()
        .unwrap()
        .pending
        .iter()
        .any(|op| op.kind == PendingGovKind::DeviceReEnrol));
    assert!(
        eventually(sim, CALL_DEADLINE * 5, || async {
            dee.routes
                .own_blob(RouteClass::General)
                .is_some_and(|route| {
                    route != old && network_route(&community, &record, &author) == Some(route)
                })
        })
        .await,
        "Dee published a fresh M/6 during catch-up"
    );
    let fresh = dee.routes.own_blob(RouteClass::General).unwrap();
    let publication = sim.network_get(&record, ROUTES).unwrap();
    assert!(publication.seq > prior.seq);
    lose_restarted_route(&community, &fresh, timeout_count).await;
    assert_eq!(barrier.phase(), BarrierPhase::CatchingUp);
    let imports = sim.route_imports_of(ARI, &fresh);
    let reads = || sim.app_gets_at(ARI, &record, ROUTES);
    let reads_at_eviction = reads();
    block_answers(&community, ARI, false);
    block_answers(&community, DEE, false);
    // A mesh send failing on the same blob shares the member call's D8
    // cap and finds no newer publication.
    assert!(ari
        .host
        .governance()
        .reread_member_route(&community.anchor, &author.to_hex(), &fresh)
        .await
        .is_none());

    // Veilid evicted Ari's import of Dee's live route; the unchanged
    // publication is imported again by the next frontier round, with no
    // dead mark to wait out and no probe.
    assert!(
        eventually(sim, REREAD_BACKOFF_MIN + CALL_DEADLINE * 4, || async {
            barrier.phase() == BarrierPhase::Passed
        })
        .await,
        "the next frontier rounds call Dee's unchanged publication"
    );
    assert_eq!(
        ari_ring_passes(),
        pass_count + 1,
        "Ari passed with one actual ring answer"
    );
    assert!(
        reads() - reads_at_eviction <= 1,
        "D8 caps Ari's M/6 re-reads at one for the record while its publication is unchanged"
    );
    assert!(
        sim.route_imports_of(ARI, &fresh) > imports,
        "Dee's same fresh route was imported again"
    );
    assert!(
        eventually(sim, LIMIT, || async {
            barrier.view().is_none() && community_key(&community, ARI) != retired
        })
        .await,
        "the verified frontier reply releases Ari's persisted re-enrolment (barrier: {:?}, key replaced: {})",
        barrier.view(),
        community_key(&community, ARI) != retired
    );
    assert_eq!(sim.network_get(&record, ROUTES), Some(publication));
    assert_eq!(dee.routes.own_blob(RouteClass::General), Some(fresh));
}

/// Netsim resets the route allocation counters on restart. Rotate first so
/// the post-restart allocation cannot reuse the last published route ID.
async fn rotate_dees_route(community: &Community, record: &str, author: &PseudonymKey) -> Vec<u8> {
    let routes = &community.nodes[DEE].routes;
    let old = routes.own_blob(RouteClass::General).unwrap();
    routes.replace_own_class(RouteClass::General);
    assert!(
        eventually(&community.sim, LIMIT, || async {
            routes.own_blob(RouteClass::General).is_some_and(|current| {
                current != old && network_route(community, record, author) == Some(current)
            })
        })
        .await,
        "Dee publishes a distinct route before the restart"
    );
    routes.own_blob(RouteClass::General).unwrap()
}

fn ari_timeouts() -> Vec<String> {
    crate::logs::logged(ARI, &["community-envelope RPC timed out"])
}

fn ari_ring_passes() -> usize {
    crate::logs::logged(
        ARI,
        &[
            "unlock barrier phase",
            "phase=passed",
            "ring=1",
            "answers=1",
        ],
    )
    .len()
}

async fn lose_restarted_route(community: &Community, fresh: &[u8], earlier_timeouts: usize) {
    let sim = &community.sim;
    let tag = blob_tag(fresh);
    assert!(
        eventually(sim, CALL_DEADLINE * 5, || async {
            ari_timeouts()
                .iter()
                .skip(earlier_timeouts)
                .any(|line| line.contains(&tag))
        })
        .await,
        "Ari's first call to Dee's restarted M/6 timed out"
    );
    assert_eq!(phase(community, ARI), BarrierPhase::CatchingUp);
    let released = || {
        sim.trace()
            .of(ARI)
            .filter(|event| *event == rekindle_netsim::RELEASES_PEER_ROUTE)
            .count()
    };
    let previous_releases = released();
    sim.fault(Fault::RemoteTestLost {
        importer: ARI,
        owner: DEE,
        class: RouteClass::General,
    });
    assert!(
        eventually(sim, CALL_DEADLINE * 10, || async {
            released() > previous_releases
        })
        .await,
        "Veilid on Ari alone declared Dee's fresh route dead"
    );
    assert_eq!(
        community.nodes[DEE]
            .routes
            .own_blob(RouteClass::General)
            .as_deref(),
        Some(fresh)
    );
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
    let retired = hold_original_re_enrolment(community).await;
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

async fn restore_creator_copy(community: &mut Community) {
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
    community.nodes[ARI]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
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
    community.nodes[COPY]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    data_root::restore(&community.sim, &community.nodes[COPY], &backup);
    let mut copy = community
        .nodes
        .remove(COPY)
        .restart(&community.sim, Duration::from_secs(1))
        .await;
    copy.public_key.clone_from(&community.nodes[ARI].public_key);
    community.nodes.push(copy);
    unlock(community, COPY).await;
}

async fn hold_original_re_enrolment(community: &mut Community) -> [u8; 32] {
    restore_creator_copy(community).await;
    let answer = commit_review(community, COPY).await;
    assert!(answer["reEnrolled"][0].get("error").is_none(), "{answer:?}");
    wait_for_review(community, ARI).await;
    community.nodes[COPY]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    community.sim.fault(Fault::OutsideDead {
        node: COPY,
        class: RouteClass::General,
    });

    // Approve the original's re-enrolment while Dee cannot answer. Her
    // answer releases the real, persisted hold and lands the inert carrier.
    let retired = community_key(community, ARI);
    community.nodes[ARI]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    block_answers(community, DEE, true);
    unlock(community, ARI).await;
    let answer = commit_review(community, ARI).await;
    assert!(
        answer["reEnrolled"][0]["heldOpId"].is_string(),
        "{answer:?}"
    );
    assert_eq!(community_key(community, ARI), retired);
    retired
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
