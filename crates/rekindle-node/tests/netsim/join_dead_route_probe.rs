//! A join retries its bootstrap exchange after the inviter's import is evicted.

use std::time::Duration;

use rekindle_ipc::protocol::{CommunityRequest, IpcRequest, LifecycleRequest};
use rekindle_netsim::{Fault, Writes, RELEASES_PEER_ROUTE};
use rekindle_records::port::RouteClass;

use crate::harness::{eventually, Community};
use crate::join_alone::holds_member;

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_live_inviter_route_is_reimported_for_the_next_bootstrap_exchange() {
    let mut community = Community::create(2, 4311).await;
    let link = community.invite().await;
    community.sim.quiesce().await;
    let (inviter, joiner) = (community.nodes[0].index, community.nodes[1].index);
    // Exercise co-presence recovery with the invite's offline path unavailable.
    let inbox = crate::join_inbox::inbox_capability(&community, &link).await;
    community.sim.fault(Fault::WriteFails {
        node: joiner,
        of: Writes::Record(inbox.record_key),
    });
    let released = || {
        (community.sim.trace().of(joiner))
            .filter(|e| *e == RELEASES_PEER_ROUTE)
            .count()
    };
    let before = released();
    community.sim.fault(Fault::CallStalls {
        node: inviter,
        stall: Some(Duration::from_hours(24)),
    });
    community.sim.fault(Fault::RemoteTestLost {
        importer: joiner,
        owner: inviter,
        class: RouteClass::General,
    });
    community.nodes[1]
        .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityJoin { invite: link },
        )))
        .await;
    let pseudonym = community.pseudonym(1).await;
    assert!(
        eventually(&community.sim, Duration::from_secs(60), || {
            std::future::ready(released() > before)
        })
        .await,
        "the joiner's one test ping of the inviter's route is lost: Veilid releases the import"
    );
    // The route answers calls again; the inviter never republishes it.
    community.sim.fault(Fault::CallStalls {
        node: inviter,
        stall: None,
    });
    let bound =
        super::dm_receipt_route::retry_step(rekindle_outbox::StreamKind::Bootstrap.policy(), 3)
            + rekindle_transport::broadcast::deadline::app_call_deadline();
    assert!(
        eventually(&community.sim, bound, || async {
            holds_member(&community, 0, &pseudonym)
        })
        .await,
        "the next bootstrap uses the same route and the inviter merges the joiner's MemberJoined"
    );
}
