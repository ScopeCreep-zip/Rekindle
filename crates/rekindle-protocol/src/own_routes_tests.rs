use super::*;
use veilid_core::{SequenceOrdering, Sequencing, Stability};

#[test]
fn receive_routes_use_a_depth_outside_the_automatic_pool() {
    let general = private_route_spec(RouteClass::General);
    let media = private_route_spec(RouteClass::Media);
    for spec in [&general, &media] {
        assert_eq!(spec.hop_count, 3);
    }
    let default = veilid_core::PrivateSpec::default();
    assert_eq!(general.sequencing, default.sequencing);
    assert_eq!(general.stability, default.stability);
    assert_eq!(media.stability, Stability::LowLatency);
    assert_eq!(media.sequencing, Sequencing::PreferUnordered);
    assert_eq!(
        media.sequencing.preferred_ordering(),
        SequenceOrdering::Unordered
    );
}
