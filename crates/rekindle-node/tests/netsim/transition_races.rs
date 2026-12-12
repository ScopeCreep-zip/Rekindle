//! #113 invariant I3: a chain record is made only under its
//! conversation's gate, after the check that the conversation goes on.
//! (The netsim runs every database call before its caller resumes, so the
//! friendship races whose windows are database calls only are forced in
//! the node's `transition_race_tests` and `participant_tests`, under the
//! database as the Host runs it.)

use std::time::Duration;

use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest, IpcResponse};

use crate::group_dm::{own_chain, view};
use crate::harness::{eventually, prove, start, SimNode};
use crate::pair::{befriend, key, LIMIT};

/// Long enough for every delivery and retry behind a step to run.
const SETTLE: Duration = Duration::from_secs(300);

async fn named(n: usize, seed: u64) -> (rekindle_netsim::Netsim, Vec<SimNode>) {
    let (sim, mut nodes) = start(n, seed).await;
    for (node, name) in nodes.iter_mut().zip(["Ari", "Bea", "Cal"]) {
        node.unlock_new_identity(name).await;
    }
    (sim, nodes)
}

/// Group accept across a leave (finding 4 of the third #113 review): Bea
/// presses Accept twice while the invite is pending (both reviews taken
/// then), the first commits, she leaves, and the second commits after the
/// leave. It finds no invite: it is refused, and no chain record or
/// writer is made for a group she left. A regression guard: before #113
/// the commit was refused as well; the transport now checks the invite
/// under the group's gate before any chain is made.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_group_accept_across_a_leave_makes_no_chain() {
    let (sim, nodes) = named(3, 603).await;
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "raid night".to_string(),
                members: vec![key(&nodes[1]), key(&nodes[2])],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group is created");
    assert!(
        eventually(&sim, LIMIT, || async {
            view(&nodes[1], &gid).await.is_some_and(|v| v.pending)
        })
        .await,
        "Bea holds the invite"
    );
    let accept_group = || {
        IpcRequest::GroupDm(GroupDmRequest::Accept {
            group_id: gid.clone(),
        })
    };
    // Two presses: both reviews taken while the invite is pending; the
    // first commits, she leaves, then the second commits.
    let second = nodes[1].answer(accept_group()).await;
    let IpcResponse::IntentRequired(second) = second else {
        panic!("the accept is held for review: {second:?}");
    };
    nodes[1].ok(accept_group()).await;
    nodes[1]
        .ok(IpcRequest::GroupDm(GroupDmRequest::Leave {
            group_id: gid.clone(),
        }))
        .await;
    let again = nodes[1]
        .call(IpcRequest::IntentCommit {
            intent_id: second.intent_id,
            proof: prove(&second),
        })
        .await;
    assert!(again.is_err(), "the repeated accept is refused");
    tokio::time::sleep(SETTLE).await;
    assert!(view(&nodes[1], &gid).await.is_none(), "Bea left the group");
    assert_eq!(
        own_chain(&nodes[1], &gid),
        None,
        "no chain writer is held for a group she left"
    );
}
