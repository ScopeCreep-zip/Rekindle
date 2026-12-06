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

#[test]
fn a_route_lost_before_publication_is_reallocated() {
    for reason in ["route id does not exist", "route does not exist"] {
        let error = allocation_error(VeilidAPIError::InvalidTarget {
            message: reason.to_owned(),
        });
        assert!(matches!(error, AllocError::TryAgain(message) if message == reason));
    }
    let unrelated = allocation_error(VeilidAPIError::InvalidTarget {
        message: "unexpected target".to_owned(),
    });
    assert!(matches!(unrelated, AllocError::Fatal(_)));
}

#[tokio::test(start_paused = true)]
async fn relay_publication_race_retries_and_charges_only_the_success() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use rekindle_route::budget::RouteBudget;
    use rekindle_route::ordered_watch::OrderedWatch;
    use rekindle_route::own_routes::OwnRoutes;

    struct PublicationRace(Arc<AtomicUsize>);

    #[async_trait::async_trait]
    impl RouteAllocator for PublicationRace {
        type Id = u32;

        async fn allocate(&self, class: RouteClass) -> Result<(u32, Vec<u8>), AllocError> {
            assert_eq!(class, RouteClass::General);
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(allocation_error(VeilidAPIError::invalid_target(
                    "route does not exist",
                )));
            }
            Ok((1, vec![2]))
        }

        fn hop_count(&self, _: RouteClass) -> Option<usize> {
            Some(3)
        }

        fn release(&self, _: &u32) {}
    }

    let attempts = Arc::new(AtomicUsize::new(0));
    let spends = Arc::new(AtomicUsize::new(0));
    let ready = Arc::new(OrderedWatch::new(true));
    let routes = OwnRoutes::new(
        PublicationRace(Arc::clone(&attempts)),
        ready.follower(),
        Arc::new(|| 1),
    );
    let paid = Arc::clone(&spends);
    routes.attach_budget(
        RouteBudget::seeded(1, 1).state(),
        Arc::new(|| 1),
        Arc::new(move |_| {
            paid.fetch_add(1, Ordering::SeqCst);
        }),
    );
    let now = tokio::time::Instant::now();
    let session = rekindle_lifecycle::SessionScope::new("relay test", Arc::new(|_| {}));

    let relay = routes
        .allocate_relay(&session)
        .await
        .expect("relay after publication loss");

    assert_eq!(relay, (1, vec![2]));
    assert_eq!(now.elapsed(), Duration::from_millis(500));
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert_eq!(spends.load(Ordering::SeqCst), 1);
}
