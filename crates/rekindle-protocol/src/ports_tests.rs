use rekindle_types::notification::AttachmentState;

use super::*;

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

#[test]
fn send_error_uses_only_the_veilid_variant() {
    for text in [
        "unrelated detail",
        "could not get remote private route",
        "Invalid target: route key does not exist",
        "Internal: route id does not exist",
        "Internal: safety route not in cache",
        "safety route id missing, try again later",
    ] {
        assert!(matches!(
            send_error(&VeilidAPIError::no_connection(text)),
            PortError::RouteUnusable(_)
        ));
        assert!(matches!(
            send_error(&VeilidAPIError::try_again(text)),
            PortError::Unreachable(_)
        ));
        assert!(matches!(
            send_error(&VeilidAPIError::internal(text)),
            PortError::Routing(_)
        ));
        assert!(matches!(
            send_error(&VeilidAPIError::invalid_target(text)),
            PortError::Routing(_)
        ));
        assert!(matches!(
            send_error(&VeilidAPIError::invalid_argument(
                "app_call", "target", text
            )),
            PortError::Send(_)
        ));
    }
    assert!(matches!(
        send_error(&VeilidAPIError::timeout()),
        PortError::Timeout(_)
    ));
}

#[test]
fn a_node_not_running_is_closed_never_a_permanent_send_failure() {
    assert!(matches!(
        send_error(&VeilidAPIError::not_initialized()),
        PortError::Closed
    ));
    assert!(matches!(
        send_error(&VeilidAPIError::shutdown()),
        PortError::Closed
    ));
    assert!(matches!(
        send_error(&VeilidAPIError::generic("anything")),
        PortError::Send(_)
    ));
}

#[test]
fn only_confirmed_detachment_turns_a_generic_failure_into_success() {
    assert!(super::detach_result(Ok(()), false).is_ok());
    assert!(super::detach_result(Err(VeilidAPIError::generic("Not attached")), true).is_ok());
    assert!(super::detach_result(Err(VeilidAPIError::not_initialized()), true).is_err());
    assert!(super::detach_result(Err(VeilidAPIError::generic("other")), false).is_err());
}
