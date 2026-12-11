//! Why a re-admission archives, not deletes (#124; Sesame s3.2 demotes a
//! superseded session and keeps it "to decrypt delayed messages"). Cat is
//! re-admitted while she still holds the room and its sessions: the
//! creator names her at a new generation in the roster it signs when it
//! adds Dan. Bea left just before, while nothing of hers could leave her,
//! so her Leave was framed on the session Cat's previous admission opened
//! and reaches Cat only after the re-admission. Cat archived that session at her re-admission, so the
//! Leave decrypts in place and is applied by Bea's own generation; had she
//! deleted it, the Leave would never decrypt and Bea would stay on Cat's
//! roster.

use rekindle_dm::Roster;
use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::Fault;

use crate::group_dm_departure::{accept, pending, roster_has, Departure};
use crate::group_dm_readmission::{creator_edits, invite, read_both_ways};
use crate::harness::{eventually, start};
use crate::pair::{befriend, key, LIMIT};

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_leave_on_the_previous_admissions_session_is_applied_after_a_re_admission() {
    let (sim, mut nodes) = start(4, 330).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat", "Dan"]) {
        node.unlock_new_identity(name).await;
    }
    for i in 1..4 {
        befriend(&sim, &nodes[i], &nodes[0]).await;
    }
    let (bea, cat, dan) = (key(&nodes[1]), key(&nodes[2]), key(&nodes[3]));
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "one room".to_owned(),
                members: vec![bea.clone(), cat.clone()],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group id");
    for node in &nodes[1..3] {
        assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
        accept(node, &gid).await;
    }
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "before").await;
    // Bea leaves while nothing of hers leaves her: her Leave is framed on
    // the session Cat's first admission opened, and waits.
    let rendezvous = crate::group_dm_readmission_rejected::rendezvous_of(&nodes[0], &gid);
    crate::group_dm_readmission_rejected::silent(&sim, 1, &rendezvous);
    nodes[1]
        .ok(IpcRequest::GroupDm(Departure::Leave.request(gid.clone())))
        .await;
    // The creator names Cat at a new generation in the roster it signs
    // when it adds Dan; Cat, still holding the room, applies it.
    creator_edits(&nodes[0], &gid, |roster| {
        let members = roster
            .into_members()
            .into_iter()
            .map(|mut m| {
                if m.identity == cat {
                    m.membership_generation[0] ^= 0xff;
                }
                m
            })
            .collect();
        Roster::from_stored(members).expect("the edited roster")
    })
    .await;
    invite(&nodes[0], &gid, &dan).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[3], &gid)).await);
    accept(&nodes[3], &gid).await;
    assert!(
        eventually(&sim, LIMIT * 4, || roster_has(&nodes[2], &gid, &dan)).await,
        "Cat applied the grow that re-admits her"
    );
    assert!(
        eventually(&sim, LIMIT, || async {
            !crate::logs::logged(2, &["previous group admission archived"]).is_empty()
        })
        .await,
        "Cat archived the previous admission's sessions"
    );
    assert!(
        roster_has(&nodes[2], &gid, &bea).await,
        "Bea's Leave has not reached Cat yet"
    );
    crate::group_dm_readmission_rejected::heard(&sim, 1);
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 8, || async {
            !roster_has(&nodes[2], &gid, &bea).await
        })
        .await,
        "Bea's Leave, framed on the previous admission's session, is applied by Cat"
    );
}
