use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rekindle_lifecycle::SessionScope;
use rekindle_records::port::RouteClass;
use rekindle_route::budget::RouteBudget;
use rekindle_route::ordered_watch::OrderedWatch;
use rekindle_route::own_routes::{AllocError, OwnRoutes, RouteAllocator};
use veilid_core::{BareRouteId, RouteBlob, CRYPTO_KIND_VLD0};

use super::*;
use crate::node::{start_detached, NodeConfig};
use crate::own_routes::VeilidRouteAllocator;

struct TestNode(NodeConfig);

impl TestNode {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "route-registry-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        Self(NodeConfig {
            app_namespace: name.clone(),
            storage_dir: std::env::temp_dir().join(name).to_str().unwrap().into(),
            ..NodeConfig::default()
        })
    }

    async fn start(
        &self,
        mut release: impl FnMut(RouteId) -> VeilidAPIResult<()>,
    ) -> Result<VeilidAPI, ProtocolError> {
        start_detached(&self.0, Arc::new(|_| {}), |_, id| release(id)).await
    }
}

impl Drop for TestNode {
    fn drop(&mut self) {
        let dir = PathBuf::from(&self.0.storage_dir);
        if dir.exists() {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}

fn route_id(n: u8) -> RouteId {
    RouteId::new(CRYPTO_KIND_VLD0, BareRouteId::new(&[n; 32]))
}

async fn rows(api: &VeilidAPI) -> BTreeSet<RouteId> {
    let table = open(api).await.unwrap();
    table
        .get_keys(ROUTE_ID_COLUMN)
        .await
        .unwrap()
        .into_iter()
        .map(|key| std::str::from_utf8(&key).unwrap().parse().unwrap())
        .collect()
}

fn unknown_route() -> VeilidAPIError {
    VeilidAPIError::invalid_argument("release_private_route", "key", "")
}

/// The registry is on disk. Only Veilid's allocated-route store is modeled,
/// with a separate saved copy that an unclean exit leaves untouched.
#[derive(Default)]
struct RouteStore {
    live: BTreeSet<RouteId>,
    saved: BTreeSet<RouteId>,
    next_id: u8,
}

impl RouteStore {
    fn allocate(&mut self) -> RouteBlob {
        self.next_id += 1;
        let id = route_id(self.next_id);
        assert!(self.live.insert(id.clone()));
        RouteBlob {
            route_id: id,
            blob: vec![self.next_id],
        }
    }

    fn save(&mut self) {
        self.saved.clone_from(&self.live);
    }

    fn reload(&mut self) {
        self.live.clone_from(&self.saved);
    }

    fn release(&mut self, id: &RouteId) -> VeilidAPIResult<()> {
        if self.live.remove(id) {
            Ok(())
        } else {
            Err(unknown_route())
        }
    }
}

struct MockAllocator {
    registry_allocator: VeilidRouteAllocator,
    store: Arc<Mutex<RouteStore>>,
}

#[async_trait::async_trait]
impl RouteAllocator for MockAllocator {
    type Id = RouteId;

    async fn allocate(&self, _: RouteClass) -> Result<(RouteId, Vec<u8>), AllocError> {
        self.registry_allocator
            .allocate_with(async { Ok(self.store.lock().allocate()) })
            .await
    }

    fn hop_count(&self, _: RouteClass) -> Option<usize> {
        Some(3)
    }

    fn release(&self, id: &RouteId) {
        self.store.lock().release(id).unwrap();
    }
}

async fn allocate_routes(
    api: &VeilidAPI,
    store: &Arc<Mutex<RouteStore>>,
) -> (Arc<OwnRoutes<MockAllocator>>, BTreeSet<RouteId>, RouteId) {
    let ready = Arc::new(OrderedWatch::new(true));
    let owner = OwnRoutes::new(
        MockAllocator {
            registry_allocator: VeilidRouteAllocator::new(api.clone()),
            store: Arc::clone(store),
        },
        ready.follower(),
        Arc::new(|| 1),
    );
    owner.attach_budget(
        RouteBudget::seeded(3, 1).state(),
        Arc::new(|| 1),
        Arc::new(|_| {}),
    );
    let session = SessionScope::new("relay registry test", Arc::new(|_| {}));
    let (ids, relay) = tokio::time::timeout(Duration::from_secs(5), async {
        owner.want_all();
        owner.available(RouteClass::General).await;
        owner.available(RouteClass::Media).await;
        let (relay, _) = owner.allocate_relay(&session).await.unwrap();
        let ids = BTreeSet::from([
            owner.id(RouteClass::General).unwrap(),
            owner.id(RouteClass::Media).unwrap(),
            relay.clone(),
        ]);
        assert_eq!(ids.len(), 3);
        (ids, relay)
    })
    .await
    .unwrap();
    (owner, ids, relay)
}

#[tokio::test]
async fn restart_after_crash_releases_all_earlier_routes_before_allocating() {
    let node = TestNode::new();
    let api = node.start(|_| panic!("no previous routes")).await.unwrap();
    let store = Arc::new(Mutex::new(RouteStore::default()));
    let (owner, earlier, _) = allocate_routes(&api, &store).await;
    assert_eq!(rows(&api).await, earlier);
    store.lock().save();
    // Only shut down the real API used by the registry fixture. The mock
    // route owner gets no shutdown and its store gets no further saves.
    drop(owner);
    api.shutdown().await;
    store.lock().reload();

    let api = node.start(|id| store.lock().release(&id)).await.unwrap();
    assert!(store.lock().live.is_empty(), "old routes survived startup");
    assert_eq!(rows(&api).await, earlier, "release is still unsaved");
    let (owner, fresh, _) = allocate_routes(&api, &store).await;
    assert!(earlier.is_disjoint(&fresh));
    assert_eq!(store.lock().live, fresh);
    owner.shutdown().await;
    api.shutdown().await;
}

#[tokio::test]
async fn restart_repeats_releases_lost_in_a_crash_before_save() {
    let node = TestNode::new();
    let api = node.start(|_| panic!("no previous routes")).await.unwrap();
    let store = Arc::new(Mutex::new(RouteStore::default()));
    let (owner, earlier, _) = allocate_routes(&api, &store).await;
    drop(owner);
    store.lock().save();
    api.shutdown().await;

    for _ in 0..2 {
        store.lock().reload();
        assert_eq!(store.lock().live, earlier);
        let api = node.start(|id| store.lock().release(&id)).await.unwrap();
        assert!(store.lock().live.is_empty());
        assert_eq!(rows(&api).await, earlier);
        api.shutdown().await;
    }

    store.lock().save();
    let api = node.start(|id| store.lock().release(&id)).await.unwrap();
    assert!(rows(&api).await.is_empty());
    assert!(store.lock().live.is_empty());
    api.shutdown().await;
}

#[tokio::test]
async fn restart_after_clean_shutdown_releases_the_active_relay_offer() {
    let node = TestNode::new();
    let api = node.start(|_| panic!("no previous routes")).await.unwrap();
    let store = Arc::new(Mutex::new(RouteStore::default()));
    let (owner, earlier, relay) = allocate_routes(&api, &store).await;
    owner.shutdown().await;
    assert_eq!(rows(&api).await, earlier, "shutdown leaves registry rows");
    assert_eq!(store.lock().live, BTreeSet::from([relay.clone()]));
    store.lock().save();
    api.shutdown().await;
    store.lock().reload();

    let api = node.start(|id| store.lock().release(&id)).await.unwrap();
    assert!(store.lock().live.is_empty());
    assert_eq!(rows(&api).await, BTreeSet::from([relay]));
    api.shutdown().await;
}

#[tokio::test]
async fn recovery_keeps_released_rows_and_removes_unknown_rows() {
    let node = TestNode::new();
    let api = node.start(|_| panic!("no previous routes")).await.unwrap();
    let allocator = VeilidRouteAllocator::new(api.clone());
    let released = route_id(1);
    let unknown = route_id(2);
    for id in [&released, &unknown] {
        let (allocated, _) = allocator
            .allocate_with(async {
                Ok(RouteBlob {
                    route_id: id.clone(),
                    blob: vec![1],
                })
            })
            .await
            .unwrap();
        assert_eq!(&allocated, id);
    }
    assert_eq!(
        rows(&api).await,
        BTreeSet::from([released.clone(), unknown.clone()])
    );
    api.shutdown().await;

    let api = node
        .start(|id| {
            if id == released {
                Ok(())
            } else {
                assert_eq!(id, unknown);
                Err(unknown_route())
            }
        })
        .await
        .unwrap();
    assert_eq!(rows(&api).await, BTreeSet::from([released]));
    api.shutdown().await;
}

#[tokio::test]
async fn recovery_fails_startup_on_other_release_errors() {
    let node = TestNode::new();
    let api = node.start(|_| panic!("no previous routes")).await.unwrap();
    let id = route_id(1);
    record(&open(&api).await.unwrap(), &id).await.unwrap();
    api.shutdown().await;

    let result = node.start(|_| Err(VeilidAPIError::NotInitialized)).await;
    assert!(matches!(
        result,
        Err(ProtocolError::OwnRouteRecovery("could not release a route"))
    ));
    let api = node.start(|_| Ok(())).await.unwrap();
    assert_eq!(rows(&api).await, BTreeSet::from([id]));
    api.shutdown().await;
}

#[tokio::test]
async fn recovery_fails_startup_when_registry_data_cannot_be_read() {
    let node = TestNode::new();
    let api = node.start(|_| panic!("no previous routes")).await.unwrap();
    open(&api)
        .await
        .unwrap()
        .store(
            ROUTE_ID_COLUMN,
            b"invalid route id".as_slice().into(),
            Vec::new().into(),
        )
        .await
        .unwrap();
    api.shutdown().await;

    let result = node.start(|_| panic!("unreadable id")).await;
    assert!(matches!(
        result,
        Err(ProtocolError::OwnRouteRecovery(
            "invalid route registry entry"
        ))
    ));
}

#[tokio::test]
async fn recovery_fails_startup_when_registry_cannot_be_opened() {
    let node = TestNode::new();
    let api = node.start(|_| panic!("no previous routes")).await.unwrap();
    let config = api.config().unwrap();
    let (_, filename) = api
        .list_table_dbs()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == OWN_ROUTES_TABLE)
        .unwrap();
    assert_eq!(config.namespace, "");
    let database = PathBuf::from(&config.table_store.directory).join(filename);
    api.shutdown().await;
    // Replace the native database with a directory SQLite cannot open.
    std::fs::remove_file(&database).unwrap();
    std::fs::create_dir(&database).unwrap();

    let result = node.start(|_| panic!("unopened registry")).await;
    assert!(matches!(
        result,
        Err(ProtocolError::OwnRouteRecovery(
            "could not open the route registry"
        ))
    ));
}
