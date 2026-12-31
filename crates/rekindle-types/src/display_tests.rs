use super::{CircuitSummary, NetworkState};
use crate::subscription_events::{
    OwnRecordsPhase, OwnRouteDownSet, OwnRouteOutage, RouteAvailability, RoutePauseCause,
};

fn state(
    route_paused: Option<RoutePauseCause>,
    own_route_down: OwnRouteDownSet,
) -> serde_json::Value {
    serde_json::to_value(NetworkState {
        attachment_state: "attached_good".into(),
        is_attached: true,
        public_internet_ready: true,
        general_route: RouteAvailability::Idle,
        media_route: RouteAvailability::Allocating,
        can_write: true,
        bars: 3,
        own_records: OwnRecordsPhase::Held,
        own_records_error: None,
        route_paused,
        own_route_down,
        uptime_secs: 0,
        peer_count: 0,
        route_age_secs: None,
        circuit_summary: CircuitSummary::default(),
    })
    .unwrap()
}

/// Plan RV1g: the network state carries which classes are down and since
/// when, so a window opened mid-outage shows it at hydrate.
#[test]
fn the_network_state_carries_our_route_outages() {
    let none = state(None, OwnRouteDownSet::default());
    assert!(none["ownRouteDown"]["general"].is_null());
    assert!(none["ownRouteDown"]["media"].is_null());
    let down = state(
        None,
        OwnRouteDownSet {
            general: Some(OwnRouteOutage {
                since_ms: 1_700_000_000_000,
                reason: "allocated route failed to test".into(),
            }),
            media: None,
        },
    );
    assert_eq!(
        down["ownRouteDown"]["general"],
        serde_json::json!({"sinceMs": 1_700_000_000_000_u64, "reason": "allocated route failed to test"})
    );
    assert!(down["ownRouteDown"]["media"].is_null());
}

/// Plan RV1: the network state carries the pause and its cause, so a window
/// opened while paused shows it at hydrate; `null` when no class is paused.
#[test]
fn the_network_state_carries_the_route_pause() {
    let paused = |cause| state(cause, OwnRouteDownSet::default())["routePaused"].clone();
    assert_eq!(paused(Some(RoutePauseCause::Exhausted)), "exhausted");
    assert_eq!(paused(Some(RoutePauseCause::Unreadable)), "unreadable");
    assert!(paused(None).is_null());
}
