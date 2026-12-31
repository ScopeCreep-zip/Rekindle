//! Tests for the Veilid ports: the peer-route and send error mapping, the
//! update translation and detach (moved out of `ports.rs`, file ceiling).

use rekindle_types::notification::AttachmentState;

/// Only the peer's unresolved route makes it `RouteUnusable`; a
/// `NoConnection` or `InvalidTarget` on our side keeps the peer's route
/// (plan VU5, synthesis #9).
#[test]
fn only_the_peers_unresolved_route_is_route_unusable() {
    use rekindle_records::port::PortError;
    use veilid_core::VeilidAPIError;

    let peer = VeilidAPIError::no_connection(super::REMOTE_ROUTE_UNRESOLVED);
    assert!(super::peer_route_unusable(&peer));
    assert!(matches!(
        super::send_error(&peer),
        PortError::RouteUnusable(_)
    ));
    for ours in [
        VeilidAPIError::no_connection("no routing domain"),
        VeilidAPIError::no_connection("No peer info for stub private route"),
        VeilidAPIError::invalid_target("Own node info must be published to use private route"),
    ] {
        assert!(!super::peer_route_unusable(&ours), "{ours}");
        assert!(
            matches!(super::send_error(&ours), PortError::Send(_)),
            "{ours}"
        );
    }
    // A lost question (the reply deadline elapsed, as a call into a
    // released route ends) keeps its own type, so a member call
    // re-reads `M`/6 after it (plan E3.4 S4).
    assert!(matches!(
        super::send_error(&VeilidAPIError::timeout()),
        PortError::Timeout(_)
    ));
}

/// Every attached state veilid-core can emit maps to an attached state
/// on our side, through the string [`super::to_port_event`] carries.
///
/// `from_veilid_string` fails closed to `Detached`, so an upstream
/// rename or a new variant does not break the build — it silently
/// reports a healthy node as detached. veilid-core 0.5.4 did both at
/// once (added `attached_fair`, renamed `FullyAttached` ->
/// `AttachedFull`) and the changelog mentioned neither. This walks
/// upstream's own enum so the next one fails here instead. It sits
/// beside the mapping, not beside the enum in `rekindle-types`: Tier 1
/// must not depend on veilid-core (rule B2).
#[test]
fn every_veilid_attachment_string_is_understood() {
    use veilid_core::AttachmentState as Upstream;

    for upstream in [
        Upstream::Detached,
        Upstream::Attaching,
        Upstream::AttachedWeak,
        Upstream::AttachedFair,
        Upstream::AttachedGood,
        Upstream::AttachedStrong,
        Upstream::AttachedFull,
        Upstream::Detaching,
    ] {
        let rendered = upstream.to_string();
        let ours = AttachmentState::from_veilid_string(&rendered);

        assert_eq!(
            ours.is_attached(),
            upstream.is_attached(),
            "{rendered:?} parsed to {ours:?}, whose is_attached() \
             disagrees with veilid-core"
        );

        if !matches!(upstream, Upstream::Detached) {
            assert_ne!(
                ours,
                AttachmentState::Detached,
                "{rendered:?} fell through to the fail-closed Detached \
                 arm — add it to from_veilid_string"
            );
        }
    }
}

/// A detach of a node already detached is success; any other refusal is
/// the port's error (plan VU4, synthesis #12).
#[test]
fn not_attached_is_a_successful_detach() {
    use veilid_core::VeilidAPIError;
    assert!(super::detach_result(Ok(())).is_ok());
    assert!(super::detach_result(Err(VeilidAPIError::generic("Not attached"))).is_ok());
    assert!(super::detach_result(Err(VeilidAPIError::not_initialized())).is_err());
    assert!(super::detach_result(Err(VeilidAPIError::generic("other"))).is_err());
}

/// An attach of a node already attached is success; any other refusal is the
/// port's error.
#[test]
fn already_attached_is_a_successful_attach() {
    use veilid_core::VeilidAPIError;
    assert!(super::attach_result(Ok(())).is_ok());
    assert!(super::attach_result(Err(VeilidAPIError::generic("Already attached"))).is_ok());
    assert!(super::attach_result(Err(VeilidAPIError::not_initialized())).is_err());
    assert!(super::attach_result(Err(VeilidAPIError::generic("Not attached"))).is_err());
}

#[tokio::test]
async fn local_assembly_failure_reselects_once_with_the_identical_payload() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use veilid_core::VeilidAPIError;

    let original = b"same application request";
    for reason in [
        VeilidAPIError::invalid_target("route key does not exist"),
        VeilidAPIError::internal("safety route not in cache"),
        VeilidAPIError::internal("route id does not exist"),
    ] {
        assert!(matches!(
            super::send_error(&VeilidAPIError::internal(reason.to_string())),
            rekindle_records::port::PortError::LocalRouteLost(_)
        ));
        let attempts = AtomicUsize::new(0);
        let answer = super::retry_local_selection(original.to_vec(), |payload| {
            assert_eq!(payload, original);
            std::future::ready(if attempts.fetch_add(1, Ordering::Relaxed) == 0 {
                Err(VeilidAPIError::internal(reason.to_string()))
            } else {
                Ok(())
            })
        })
        .await;
        assert!(answer.is_ok());
        assert_eq!(attempts.load(Ordering::Relaxed), 2);
    }
}

#[tokio::test]
async fn local_route_symmetric_compile_loss_reselects() {
    use std::cell::Cell;
    use veilid_core::VeilidAPIError;

    let attempts = Cell::new(0);
    let answer = super::retry_local_selection(vec![7], |payload| {
        assert_eq!(payload, [7]);
        attempts.set(attempts.get() + 1);
        std::future::ready(if attempts.get() == 1 {
            Err(VeilidAPIError::try_again(
                "safety route id missing, try again later",
            ))
        } else {
            Ok(())
        })
    })
    .await;
    assert_eq!(answer, Ok(()), "local compile loss must reselect");
    assert_eq!(attempts.get(), 2);
}

#[tokio::test]
async fn a_call_timeout_and_missing_peer_import_keep_their_existing_recovery_paths() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rekindle_records::port::PortError;
    use veilid_core::VeilidAPIError;

    for error in [
        VeilidAPIError::timeout(),
        VeilidAPIError::no_connection(super::REMOTE_ROUTE_UNRESOLVED),
    ] {
        let attempts = AtomicUsize::new(0);
        let result = super::retry_local_selection(vec![1], |_| {
            attempts.fetch_add(1, Ordering::Relaxed);
            std::future::ready(Err::<(), _>(error.clone()))
        })
        .await
        .map_err(|error| super::send_error(&error));
        assert_eq!(attempts.load(Ordering::Relaxed), 1);
        assert!(matches!(
            result,
            Err(PortError::Timeout(_) | PortError::RouteUnusable(_))
        ));
    }
}
