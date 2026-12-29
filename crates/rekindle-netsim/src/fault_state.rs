//! Active simulation faults and the limits they apply to record operations.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;

use rekindle_records::port::RecordValue;

use crate::network::NetRecord;

/// A replica value served to the next few gets of one subkey.
#[derive(Debug)]
pub(crate) struct LaggingGets {
    pub value: RecordValue,
    pub remaining: NonZeroUsize,
}

#[derive(Debug)]
pub(crate) struct AppMatch {
    pub from: usize,
    pub to: usize,
    pub matches: fn(&[u8]) -> bool,
}

#[derive(Debug)]
pub(crate) struct ParkedLocalLoss {
    pub message: AppMatch,
    pub parked: tokio::sync::oneshot::Sender<()>,
    pub resume: tokio::sync::oneshot::Receiver<()>,
}

#[derive(Debug)]
pub(crate) struct AppReplyReplacement {
    pub from: usize,
    pub to: usize,
    pub matches: fn(&[u8]) -> bool,
    pub reply: Vec<u8>,
}

/// Faults in force (plan C9.3).
#[derive(Debug, Default)]
pub(crate) struct Faults {
    pub drop_next_app: Vec<AppMatch>,
    /// Rules that drop every datagram they match until they are lifted
    /// ([`crate::Fault::DropApps`]).
    pub drop_apps: Vec<AppMatch>,
    pub hold_next_app_message: Vec<AppMatch>,
    pub park_local_message_loss: Vec<ParkedLocalLoss>,
    pub replace_next_app_reply: Vec<AppReplyReplacement>,
    pub(crate) paused_watch_placement: HashSet<(usize, String)>,
    /// Per node: how many more DHT calls answer "try again".
    pub try_again: HashMap<usize, u32>,
    pub write_try_again: HashSet<(usize, crate::faults::Writes)>,
    /// Nodes whose DHT calls all fail, as with no connection.
    pub dht_offline: HashSet<usize>,
    /// The node's sets that land below consensus, and how many replicas
    /// still take each (`0` for [`crate::Fault::WriteFails`]).
    pub write_stalls: HashMap<(usize, crate::faults::Writes), std::time::Duration>,
    pub write_limits: HashMap<(usize, crate::faults::Writes), usize>,
    /// Detached nodes: no watch change, app message or call reaches them,
    /// and they send none.
    pub detached: HashSet<usize>,
    /// Attached nodes whose public internet is not ready: their DHT calls
    /// answer "try again" and no watch is placed (Veilid 0.5.8's storage
    /// manager gates on `RoutingDomainReadyEvent`, `storage_manager/mod.rs:1096-1113`).
    pub not_ready: HashSet<usize>,
    /// Unordered node pairs that cannot reach each other: no app message
    /// or call passes, and neither reaches the replicas beside the other.
    pub partitions: HashSet<(usize, usize)>,
    /// Per mille of app messages and calls dropped.
    pub drop_per_mille: u32,
    /// Per mille of the app messages, calls and call answers each node
    /// sends that are dropped ([`crate::Fault::DropFrom`]); read only by
    /// [`crate::network::Network::lost_in_transit`], never by the DHT model.
    pub drop_from: HashMap<usize, u32>,
    pub evicted_gets: HashSet<(usize, String)>,
    pub lagging_gets: HashMap<(usize, String, u32), LaggingGets>,
    pub drop_value_changes: HashSet<(usize, String)>,
    /// Nodes whose app calls are never answered (the caller times out).
    pub unanswered: HashSet<usize>,
    /// Nodes whose answers to app calls are lost on the reply route after
    /// the handler ran and answered ([`crate::Fault::AnswerLost`]).
    pub answer_lost: HashSet<usize>,
    /// Nodes a call to whose route never resolves ([`crate::Fault::CallHangs`]).
    pub hung: HashSet<usize>,
    /// How long a call to each node's routes is stuck before it is sent
    /// ([`crate::Fault::CallStalls`]).
    pub call_stall: HashMap<usize, std::time::Duration>,
    /// How much longer an app message to each node's routes takes on its
    /// way ([`crate::Fault::MessageDelays`]).
    pub message_delay: HashMap<usize, std::time::Duration>,
    /// Nodes an app message to whose route is never dispatched
    /// ([`crate::Fault::SendHangs`]).
    pub send_hung: HashSet<usize>,
    /// Nodes whose next send fails at its own route's first hop.
    pub link_failure: HashSet<usize>,
    /// Number of selected local routes to evict before dispatch for a node.
    pub pool_evictions: HashMap<usize, u32>,
    /// Own routes dead from outside, by route id ([`crate::Fault::OutsideDead`]).
    pub outside_dead: HashSet<String>,
    /// (importer, route id): the importer's next remote route test of the
    /// route loses its answer ([`crate::Fault::RemoteTestLost`]).
    pub test_lost: HashSet<(usize, String)>,
    /// The (node, class) whose allocations fail their route test
    /// ([`crate::Fault::AllocationTestFails`]).
    pub allocation_test_fails: HashSet<(usize, rekindle_records::port::RouteClass)>,
    /// Nodes whose automatic pool routes fail end to end
    /// ([`crate::Fault::PoolRoutesFail`]).
    pub pool_failing: HashSet<usize>,
    /// A modified client's `min_seqnum` for its sets of a record
    /// ([`crate::Fault::MinSeqnum`]), by (node, key).
    pub min_seqnums: HashMap<(usize, String), u32>,
    /// Nodes on a network that blocks UDP ([`crate::Fault::UdpBlocked`]).
    pub udp_blocked: HashSet<usize>,
    /// Nodes whose Ordered routes lose unordered sends
    /// ([`crate::Fault::UnprovenUnorderedHops`]).
    pub unproven_unordered: HashSet<usize>,
    /// Own routes failing their loopback tests, by route id
    /// ([`crate::loopback`]).
    pub loopback: HashMap<String, crate::loopback::LoopbackRun>,
    /// Attached nodes whose public internet turned ready but has not yet
    /// proven it by a round trip ([`crate::attach`]).
    pub ready_pending: HashSet<usize>,
    /// Nodes whose process is suspended ([`crate::Fault::Sleep`]).
    pub asleep: HashSet<usize>,
    /// Nodes whose online detector says Offline since a
    /// [`crate::Fault::RouteSilentDeath`]: their loopback failures are
    /// deferred, not counted, until a round trip proves the network again
    /// ([`crate::loopback`]).
    pub detector_offline: HashSet<usize>,
}

impl Faults {
    /// Consume one network read of the lagging replica view.
    pub(crate) fn take_lagging_get(
        &mut self,
        node: usize,
        key: &str,
        subkey: u32,
    ) -> Option<RecordValue> {
        let at = (node, key.to_owned(), subkey);
        let mut lagging = self.lagging_gets.remove(&at)?;
        let value = lagging.value.clone();
        if let Some(remaining) = NonZeroUsize::new(lagging.remaining.get() - 1) {
            lagging.remaining = remaining;
            self.lagging_gets.insert(at, lagging);
        }
        Some(value)
    }

    /// The `min_seqnum` the node passes on its sets of `key` (0.5.8
    /// `set_value.rs:384-386`), 0 when it passes none.
    pub(crate) fn min_seqnum(&self, node: usize, key: &str) -> u32 {
        (self.min_seqnums.get(&(node, key.to_string()))).map_or(0, |seq| *seq)
    }
}

impl Faults {
    /// How many replicas take `node`'s set of `key`/`subkey`: `None` when
    /// no write fault selects it, else the fewest any selecting fault
    /// allows (`0` for [`Fault::WriteFails`]).
    pub(crate) fn accepting(
        &self,
        node: usize,
        key: &str,
        subkey: u32,
        record: Option<&NetRecord>,
    ) -> Option<usize> {
        self.write_limits
            .iter()
            .filter(|((n, of), _)| *n == node && of.selects(node, key, subkey, record))
            .map(|(_, accepting)| *accepting)
            .min()
    }
}
