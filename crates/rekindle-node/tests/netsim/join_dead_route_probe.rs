//! Diag 2026-11-26 RC2/RC6 (plan RH1r-c S2/S3 on the bootstrap path;
//! inventory item 25; E3.2 join step 5, D22). The joiner's call into the
//! inviter's live route gets no answer in time ([`Fault::CallStalls`], the
//! call stuck past the scenario), so the bootstrap exchange is queued, and
//! its single remote test ping of that route is lost on the slow round
//! trip ([`Fault::RemoteTestLost`]), so Veilid removes the import and tells
//! the joiner alone `dead_remote` (0.5.8 `ping_validator.rs:741-744`). The
//! inviter's loopback passes, so it never republishes. The import's
//! eviction keeps the blob, so the next bootstrap attempt imports the same
//! blob again and calls it; once the route answers, that attempt's exchange
//! lands and the inviter merges the joiner's `MemberJoined` well before the
//! old failure cache would have let the blob be called again.

use std::time::Duration;

use rekindle_ipc::protocol::{
    community::lifecycle, CommunityRequest, IpcRequest, LifecycleRequest,
};
use rekindle_netsim::{Fault, Writes, RELEASES_PEER_ROUTE};
use rekindle_records::port::RouteClass;
use rekindle_route::liveness::{FAILURE_CACHE, REFETCH_GAP};

use crate::community::Community;
use crate::harness::eventually;
use crate::join_alone::holds_member;

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_live_inviter_route_whose_test_ping_was_lost_is_imported_again_and_the_join_lands() {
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
            LifecycleRequest::CommunityJoin(lifecycle::CommunityJoin {
                invite: link,
                display_name: None,
            }),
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
    // The bootstrap backoff step after the stall ends and the exchange's
    // round trip: inside the bound the old probe needed (one re-fetch gap
    // and its backoff step), and so inside the failure cache.
    let bound = REFETCH_GAP + Duration::from_secs(40);
    assert!(bound < FAILURE_CACHE);
    assert!(
        eventually(&community.sim, bound, || async {
            holds_member(&community, 0, &pseudonym)
        })
        .await,
        "the joiner imports the inviter's unchanged route again and the inviter merges the joiner's MemberJoined"
    );
}
