//! Real Hosts on the network simulator (plan C9.3): each node is a
//! `Host::start` with `TransportSource::Ports` on a temp data root, with the
//! simulator's clock and generator, so the Host's adapters and engines
//! (governance runtime, gossip, MEK rotation) run as in production.
//! Requests go through `HostApi::call`; a held request is proved as the
//! CLI's `helpers::send` proves it.

use std::sync::Arc;
use std::time::Duration;

use rekindle_ipc::protocol::{host, IpcRequest, IpcResponse};
use rekindle_ipc::HostApi;
use rekindle_netsim::Netsim;
use rekindle_node::host::{Host, ShellHooks};
use rekindle_types::intent::{IntentProof, IntentReview, ProofRequired};
use rekindle_types::subscription_events::{
    FriendEvent, GovernanceEvent, StreamFrame, SubscriptionEvent,
};
use tracing::Instrument;

/// Every simulated identity's passphrase.
pub const PASSPHRASE: &str = "netsim passphrase";

/// A simulated node running a real Host.
pub struct SimNode {
    pub index: usize,
    pub host: Arc<Host>,
    pub(crate) db: Arc<rekindle_db::DbHandle>,
    /// The unlocked identity's public key, once [`unlock_new_identity`] ran.
    pub public_key: Option<String>,
    /// The node's route port, the one its Host holds, to read our routes.
    pub routes: Arc<dyn rekindle_records::port::RoutePort>,
    pub(crate) dir: tempfile::TempDir,
    pub mode: crate::shell_node::SimMode,
}

/// A request the host refused.
#[derive(Debug)]
pub struct Refused {
    pub code: u32,
    pub message: String,
}

/// `n` nodes on one network for run `seed`, each running a Host; the pump
/// is started (every node attached).
pub async fn start(n: usize, seed: u64) -> (Netsim, Vec<SimNode>) {
    start_with(n, seed, &|_| (crate::shell_node::SimMode::Daemon, None)).await
}

/// Node `i`'s mode and shell hooks ([`start_with`]).
pub type NodeFor<'a> =
    &'a dyn Fn(usize) -> (crate::shell_node::SimMode, Option<Arc<dyn ShellHooks>>);

/// [`start`], node `i` in the mode and with the shell hooks `node_for(i)`
/// (`HostConfig::shell`), as the desktop's.
pub async fn start_with(n: usize, seed: u64, node_for: NodeFor<'_>) -> (Netsim, Vec<SimNode>) {
    // `RUST_LOG` shows a scenario's Host logs (`--nocapture`); the run's
    // WARN and ERROR events are counted per node ([`crate::logs`]).
    crate::logs::install();
    // A Host's database thread is work the paused clock waits for (S8).
    let _ = rekindle_db::watch_calls(&SimDb);
    // So is the blocking work a Host starts: it runs inline (F11).
    let _ = rekindle_lifecycle::watch_blocking(&SimDb);
    let (sim, nodes) = Netsim::nodes(n, seed);
    let mut hosts = Vec::with_capacity(n);
    for node in nodes {
        let dir = tempfile::tempdir().expect("temp dir");
        let routes = Arc::clone(&node.ports.routes);
        let index = node.index;
        let (mode, shell) = node_for(index);
        let (host, db) = crate::restart::host_on(node, &dir, shell, mode).await;
        hosts.push(SimNode {
            index,
            host,
            db,
            public_key: None,
            routes,
            dir,
            mode,
        });
    }
    let _pump = sim.start();
    sim.quiesce().await;
    (sim, hosts)
}

/// The span a node's Host work runs in ([`crate::logs::NODE_SPAN`]).
pub(crate) fn node_span(node: usize) -> tracing::Span {
    tracing::info_span!(target: "netsim", "netsim_node", node = node as u64)
}

/// The database calls the simulation counts ([`rekindle_netsim::db_call`]).
struct SimDb;

impl rekindle_db::CallWatch for SimDb {
    fn begin(&self) -> rekindle_db::CallToken {
        rekindle_netsim::db_call().map(|call| Box::new(call) as Box<dyn Send>)
    }

    fn queued(&self) {
        rekindle_netsim::db_queued();
    }
}

impl rekindle_lifecycle::BlockingWatch for SimDb {
    fn inline(&self) -> bool {
        rekindle_netsim::on_sim_thread()
    }
}

/// The proof `review` asks for, as the CLI gives it with `--yes`,
/// `--confirm=<subject>` and the identity's passphrase.
pub(crate) fn prove(review: &IntentReview) -> IntentProof {
    match review.proof {
        ProofRequired::None | ProofRequired::Commit => IntentProof::Commit,
        ProofRequired::Acknowledge => IntentProof::Acknowledged,
        ProofRequired::TypeSubject => IntentProof::Typed(review.subject.typed_name().to_owned()),
        ProofRequired::Passphrase => IntentProof::Passphrase(PASSPHRASE.to_string().into()),
    }
}

impl SimNode {
    /// Send `request`; prove and commit it whenever the gate holds it.
    pub async fn call(&self, request: IpcRequest) -> Result<serde_json::Value, Refused> {
        self.call_inner(request)
            .instrument(node_span(self.index))
            .await
    }

    async fn call_inner(&self, request: IpcRequest) -> Result<serde_json::Value, Refused> {
        let mut answer = self.host.call(self.mode.caller(), request).await;
        loop {
            match answer {
                IpcResponse::Ok { data, .. } => return Ok(data),
                IpcResponse::IntentRequired(review) => {
                    let commit = IpcRequest::IntentCommit {
                        intent_id: review.intent_id,
                        proof: prove(&review),
                    };
                    answer = self.host.call(self.mode.caller(), commit).await;
                }
                IpcResponse::Error { code, message, .. } => return Err(Refused { code, message }),
            }
        }
    }

    /// The host's first answer to `request`, unproven: an intent the gate
    /// holds answers `IntentRequired` with its review.
    pub async fn answer(&self, request: IpcRequest) -> IpcResponse {
        self.host
            .call(self.mode.caller(), request)
            .instrument(node_span(self.index))
            .await
    }

    /// Send `request`, which the gate must hold for the user's review
    /// (`IntentRequired`); prove and commit it as [`call`](Self::call)
    /// does.
    pub async fn call_held(&self, request: IpcRequest) -> Result<serde_json::Value, Refused> {
        let name = format!("{request:?}");
        let held = self
            .host
            .call(self.mode.caller(), request)
            .instrument(node_span(self.index));
        let IpcResponse::IntentRequired(review) = held.await else {
            panic!("node {}: {name} was not held for review", self.index);
        };
        self.call(IpcRequest::IntentCommit {
            intent_id: review.intent_id,
            proof: prove(&review),
        })
        .await
    }

    /// The events this host publishes from now on, as a frontend
    /// subscribed to its journal sees them (`HostApi::subscribe`).
    pub async fn events(&self) -> Events {
        collect_events(self.host.subscribe(None).await.expect("the event stream"))
    }

    /// Whether any event seen so far satisfies `pred`.
    pub fn saw(events: &Events, pred: impl Fn(&SubscriptionEvent) -> bool) -> bool {
        events.0.lock().iter().any(pred)
    }

    /// The unlocked identity's `PrekeyStatus`, as the CLI's `keys prekeys
    /// status` and the debug `pqxdh_bundle_info` read it.
    pub async fn prekey_status(&self) -> rekindle_types::dto::identity::PrekeyStatus {
        serde_json::from_value(self.ok(IpcRequest::from(host::PrekeyStatus)).await)
            .expect("a prekey status")
    }

    /// [`call`](Self::call), which must succeed.
    pub async fn ok(&self, request: IpcRequest) -> serde_json::Value {
        let name = format!("{request:?}");
        match self.call(request).await {
            Ok(data) => data,
            Err(Refused { code, message }) => {
                panic!("node {}: {name} refused ({code}): {message}", self.index)
            }
        }
    }

    /// Create an identity named `name`; the create unlocks it. Returns
    /// once the unlock's own-records stage holds its records (the prekey
    /// record filled, then the profile naming it), as a user waits for
    /// their profile before adding a friend.
    pub async fn unlock_new_identity(&mut self, name: &str) {
        let created = self
            .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Create {
                display_name: Some(name.into()),
                passphrase: PASSPHRASE.into(),
            }))
            .await;
        let view: rekindle_types::dto::identity::IdentityView =
            serde_json::from_value(created).expect("the opened identity");
        self.public_key = Some(view.public_key);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
        while !self.records_held().await {
            assert!(
                tokio::time::Instant::now() < deadline,
                "node {}: own records not held",
                self.index
            );
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// The node's data root directory ([`crate::data_root`] copies it).
    pub fn root_dir(&self) -> &std::path::Path {
        self.dir.path()
    }

    /// Whether the unlocked identity's profile and mailbox are published.
    async fn records_held(&self) -> bool {
        let shown = self
            .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Show))
            .await;
        ["profileDhtKey", "mailboxDhtKey"]
            .iter()
            .all(|field| shown[field].as_str().is_some_and(|key| !key.is_empty()))
    }
}

pub(super) fn collect_events(mut stream: rekindle_events::EventStream) -> Events {
    let seen = Events::default();
    let sink = Arc::clone(&seen.0);
    tokio::spawn(async move {
        while let Some(frame) = stream.next().await {
            if let StreamFrame::Event(sequenced) = frame {
                sink.lock().push(sequenced.event);
            }
        }
    });
    seen
}

/// What a host published since [`SimNode::events`] subscribed.
#[derive(Clone, Default)]
pub struct Events(Arc<parking_lot::Mutex<Vec<SubscriptionEvent>>>);

impl Events {
    /// The governance events, in order.
    pub fn governance(&self) -> Vec<GovernanceEvent> {
        self.0
            .lock()
            .iter()
            .filter_map(|event| match event {
                SubscriptionEvent::Governance(event) => Some(event.clone()),
                _ => None,
            })
            .collect()
    }

    /// The friend events, in order.
    pub fn friend(&self) -> Vec<FriendEvent> {
        self.0
            .lock()
            .iter()
            .filter_map(|event| match event {
                SubscriptionEvent::Friend(event) => Some(event.clone()),
                _ => None,
            })
            .collect()
    }

    /// How many friend events about `peer` match `pick`.
    pub fn count(&self, peer: &str, pick: fn(&FriendEvent) -> Option<&str>) -> usize {
        self.friend()
            .iter()
            .filter(|event| pick(event) == Some(peer))
            .count()
    }

    /// How many published events match `pick`.
    pub fn matching(&self, pick: impl Fn(&SubscriptionEvent) -> bool) -> usize {
        self.0.lock().iter().filter(|event| pick(event)).count()
    }

    /// Whether any published event matches `pick`.
    pub fn any(&self, pick: impl Fn(&SubscriptionEvent) -> bool) -> bool {
        self.0.lock().iter().any(pick)
    }
}

/// Wait (in simulated time) until `check` holds, up to `limit`.
pub async fn eventually<F, Fut>(sim: &Netsim, limit: Duration, mut check: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        if check().await {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        sim.quiesce().await;
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}
