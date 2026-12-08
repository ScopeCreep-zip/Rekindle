use std::cell::Cell;

use veilid_core::VeilidAPIError;

use super::forget_if_peer_side;

fn forgets(e: &VeilidAPIError) -> bool {
    let forgot = Cell::new(false);
    forget_if_peer_side(e, || forgot.set(true));
    forgot.get()
}

/// Our released safety route at teardown answers `InvalidTarget`, our
/// first hop down `NoConnection` with another text: the peer's route
/// stays imported (live finding CR3).
#[test]
fn our_side_failure_at_teardown_keeps_the_peer_route() {
    assert!(!forgets(&VeilidAPIError::invalid_target("route released")));
    assert!(!forgets(&VeilidAPIError::no_connection(
        "no routing domain"
    )));
}

/// The peer's route not in Veilid's remote cache is theirs: forgotten.
#[test]
fn an_unresolved_remote_route_is_forgotten() {
    assert!(forgets(&VeilidAPIError::no_connection(
        "could not get remote private route"
    )));
}

#[tokio::test]
async fn local_route_voice_frame_retries_the_same_import_and_bytes() {
    let route = "VLD0:AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA"
        .parse::<veilid_core::RouteId>()
        .expect("route ID");
    let attempts = Cell::new(0);

    let result = super::send_imported_frame(
        &route,
        vec![4, 6],
        |target, payload| {
            assert_eq!(target, route);
            assert_eq!(payload, [4, 6]);
            attempts.set(attempts.get() + 1);
            std::future::ready(if attempts.get() == 1 {
                Err(VeilidAPIError::try_again(
                    "safety route id missing, try again later",
                ))
            } else {
                Ok(())
            })
        },
        || panic!("local route loss must retain the peer import"),
    )
    .await;

    assert!(result.is_ok(), "voice frame must reselect: {result:?}");
    assert_eq!(attempts.get(), 2);
}
