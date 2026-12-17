//! App messages and calls on the simulated network (plan C9.3). A message
//! or call queues for the pump, arriving after its latency
//! ([`crate::latency::MESSAGE`]); a call's reply travels back one more
//! latency later, who gives up after Veilid's reply timeout.
//!
//! Ordinary sends and unpinned replies use the four-hop pool. A manual
//! receive route can only match the ordinary selector when its hop count
//! and ordering match and its published bit is clear. An answer uses
//! the incoming route as its preferred route while it is still allocated.
//! Loss in transit leaves the caller waiting for Veilid's answer deadline.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use rekindle_records::port::{
    check_message_len, AppCallId, AppMessagePort, DispatchCheck, PeerTarget, PortError, PortEvent,
};
use rekindle_types::config::{SafetyProfile, SequencingPreference};
use tokio::sync::oneshot;

use crate::latency;
use crate::network::{Network, RouteEntry};
use crate::routes::RouteOrdering;

/// Veilid's default RPC timeout (`network.rpc.timeout_ms`,
/// Veilid 0.5.8 `veilid_config.rs:944`).
pub const RPC_TIMEOUT: Duration = Duration::from_millis(5_000);

/// The reply deadline uses the production safety selection's hop count.
pub use rekindle_types::config::answer_wait as call_timeout;

/// What a detached node's sends answer: its RPC processor is shut down
/// (Veilid 0.5.8 `rpc_app_message.rs:18`, `rpc_app_call.rs:18`, `:165`: `TryAgain`
/// "not started up"), which our Veilid port maps to `Send`
/// (`rekindle-protocol` `ports.rs` `send_error`).
fn not_started() -> PortError {
    PortError::Send("try again: not started up".into())
}

/// Whether a send under `profile` to `route` is lost on hops never proven
/// on its ordering ([`crate::Fault::UnprovenUnorderedHops`]): the route is
/// Ordered, its owner under the fault, and the send unordered (our
/// `NoPreference` is Veilid's `PreferUnordered`, `rekindle-protocol`
/// `dht/backend.rs:37`).
fn lost_on_unproven_hops(
    faulted: &HashSet<usize>,
    route: &RouteEntry,
    profile: &SafetyProfile,
) -> bool {
    route.ordering == RouteOrdering::Ordered
        && profile.sequencing == SequencingPreference::NoPreference
        && faulted.contains(&route.node)
}

/// A node's app messages and calls.
pub struct FakeMessages {
    node: usize,
    net: Arc<Network>,
}

impl FakeMessages {
    pub(crate) fn new(node: usize, net: Arc<Network>) -> Self {
        Self { node, net }
    }

    /// Consume an eviction between selection and assembly, before dispatch.
    fn pool_route_evicted(&self) -> bool {
        let mut inner = self.net.inner.lock();
        let Some(remaining) = inner.faults.pool_evictions.get_mut(&self.node) else {
            return false;
        };
        *remaining -= 1;
        if *remaining == 0 {
            inner.faults.pool_evictions.remove(&self.node);
        }
        let hops = rekindle_types::config::SAFETY_ROUTE_HOP_COUNT;
        inner.trace.push(
            self.node,
            format!("local pool route evicted at {hops} hops"),
        );
        true
    }

    /// Whether this node's automatic pool routes fail end to end
    /// ([`crate::Fault::PoolRoutesFail`]).
    fn pool_failing(&self) -> bool {
        self.net
            .inner
            .lock()
            .faults
            .pool_failing
            .contains(&self.node)
    }

    /// The node owning `target`'s route, `None` when its owner released
    /// it, it is broken end to end ([`crate::loopback`]), `target` is dead
    /// from outside ([`crate::Fault::OutsideDead`]), this node's pool
    /// safety routes fail ([`crate::Fault::PoolRoutesFail`]), or `profile`'s
    /// unordered send crosses its unproven hops
    /// ([`crate::Fault::UnprovenUnorderedHops`]): what is sent is lost; `RouteUnusable` when this node's cache does not
    /// resolve it (Veilid's `NoConnection`, [`crate::routes`]) or the first
    /// hop of its safety route fails ([`crate::Fault::RouteLinkFailure`], a
    /// `Send` error: our side, the peer's route kept);
    /// `Send` when this node is detached.
    fn route_owner(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
    ) -> Result<Option<usize>, PortError> {
        if self.net.inner.lock().faults.detached.contains(&self.node) {
            return Err(not_started());
        }
        if !self.net.resolve_route(self.node, target.as_str()) {
            return Err(PortError::RouteUnusable(format!(
                "no connection: route {} could not be resolved",
                target.as_str()
            )));
        }
        self.net.select_safety(self.node, profile);
        if self.pool_route_evicted() {
            return Err(PortError::LocalRouteLost(
                "local safety route evicted before dispatch".into(),
            ));
        }
        if self.net.first_hop_failed(self.node) {
            // Our side: the port keeps the peer's route (`rekindle-protocol`
            // `ports.rs` `peer_route_unusable`, plan VU5).
            return Err(PortError::Send(
                "no connection: the safety route's first hop failed".into(),
            ));
        }
        if self.net.route_broken(target.as_str())
            || self.net.outside_dead(target.as_str())
            || self.pool_failing()
        {
            return Ok(None);
        }
        let inner = self.net.inner.lock();
        Ok(inner
            .routes
            .get(target.as_str())
            .filter(|r| !lost_on_unproven_hops(&inner.faults.unproven_unordered, r, profile))
            .map(|r| r.node))
    }
}

impl FakeMessages {
    fn holds_message(&self, to: usize, message: &[u8]) -> bool {
        self.holds_next(to, message, "AppMessage")
            || self.net.inner.lock().faults.send_hung.contains(&to)
    }

    /// Whether a [`crate::Netsim::hold_next_app_message`] rule holds this
    /// datagram (an app message or an app call's question) before dispatch.
    fn holds_next(&self, to: usize, message: &[u8], label: &str) -> bool {
        let mut inner = self.net.inner.lock();
        if let Some(index) = inner
            .faults
            .hold_next_app_message
            .iter()
            .position(|rule| rule.from == self.node && rule.to == to && (rule.matches)(message))
        {
            inner.faults.hold_next_app_message.remove(index);
            inner
                .trace
                .push(self.node, format!("selected {label} held to {to}"));
            return true;
        }
        false
    }

    /// The local safety route selected for a matching datagram is evicted
    /// before dispatch: the failure is parked, then returned to the
    /// retrying sender ([`crate::Netsim::park_local_message_loss`]).
    async fn park_local_loss(&self, to: usize, message: &[u8]) -> Result<(), PortError> {
        let local_loss = {
            let mut inner = self.net.inner.lock();
            let losses = &mut inner.faults.park_local_message_loss;
            losses
                .iter()
                .position(|loss| {
                    let rule = &loss.message;
                    rule.from == self.node && rule.to == to && (rule.matches)(message)
                })
                .map(|index| losses.remove(index))
        };
        if let Some(loss) = local_loss {
            let _ = loss.parked.send(());
            let _ = loss.resume.await;
            return Err(PortError::LocalRouteLost(
                "local safety route evicted before dispatch".into(),
            ));
        }
        Ok(())
    }

    /// A message to `target` over a pool safety route.
    async fn send_over(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
        check: Option<&DispatchCheck<'_>>,
    ) -> Result<bool, PortError> {
        check_message_len(&message)?;
        self.net.awake(self.node).await;
        let recipient = self.route_owner(target, profile)?;
        if let Some(check) = check {
            if !check().await? {
                return Ok(false);
            }
        }
        let Some(to) = recipient else {
            // Dispatched into a released route: lost, and still "sent".
            if let Some(slot) = self.net.inner.lock().nodes.get_mut(self.node) {
                slot.messages_lost += 1;
            }
            return Ok(true);
        };
        self.park_local_loss(to, &message).await?;
        if self.holds_message(to, &message) {
            // Stuck before the first hop takes it: nothing ends it.
            return std::future::pending().await;
        }
        // Fire and forget: a dropped message still "sent".
        let slow = self.net.inner.lock().faults.message_delay.get(&to).copied();
        let delay = self.net.latency.draw(self.node, latency::MESSAGE) + slow.unwrap_or_default();
        self.net.send_after(
            self.node,
            to,
            "AppMessage",
            PortEvent::AppMessage {
                message,
                route: Some(target.as_str().to_string()),
            },
            true,
            delay,
        );
        // The statement returns once it is on its way: the first hop
        // (Veilid 0.5.8 `rpc_processor/mod.rs:2262-2320`).
        tokio::time::sleep(self.net.latency.draw(self.node, latency::FIRST_HOP)).await;
        Ok(true)
    }

    /// A call to `target` over a pool safety route, answered over a pool
    /// reply route.
    async fn call_over(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
        check: Option<&DispatchCheck<'_>>,
    ) -> Result<Option<Vec<u8>>, PortError> {
        check_message_len(&message)?;
        self.net.awake(self.node).await;
        let recipient = self.route_owner(target, profile)?;
        if let Some(check) = check {
            if !check().await? {
                return Ok(None);
            }
        }
        if let Some(slot) = self.net.inner.lock().nodes.get_mut(self.node) {
            slot.app_calls += 1;
        }
        let Some(to) = recipient else {
            // Into a released route: no answer comes back.
            tokio::time::sleep(call_timeout()).await;
            return Err(PortError::Timeout("app call timed out".into()));
        };
        self.park_local_loss(to, &message).await?;
        if self.holds_next(to, &message, "AppCall") {
            // Stuck before the first hop takes the question: nothing ends it.
            return std::future::pending().await;
        }
        if self.net.inner.lock().faults.hung.contains(&to) {
            // Stuck before the answer wait: nothing is sent, nothing ends it.
            return std::future::pending().await;
        }
        let stall = self.net.inner.lock().faults.call_stall.get(&to).copied();
        if let Some(stall) = stall {
            // Stuck before it is sent, then sent: the answer wait starts after.
            tokio::time::sleep(stall).await;
        }
        let (tx, rx) = oneshot::channel();
        let (call_id, replacement) = {
            let mut inner = self.net.inner.lock();
            inner.next_call += 1;
            let id = inner.next_call;
            if !inner.faults.unanswered.contains(&to) {
                inner.calls.insert(id, (target.as_str().to_owned(), tx));
            }
            let replacements = &mut inner.faults.replace_next_app_reply;
            let replacement = replacements
                .iter()
                .position(|entry| {
                    entry.from == self.node && entry.to == to && (entry.matches)(&message)
                })
                .map(|index| replacements.remove(index).reply);
            (id, replacement)
        };
        self.net.select_pool_reply(self.node, profile);
        let leg = || self.net.latency.draw(self.node, latency::MESSAGE);
        let (there, back) = (leg(), leg());
        self.net.send_after(
            self.node,
            to,
            "AppCall",
            PortEvent::AppCall {
                call_id: AppCallId(call_id),
                message,
                route: Some(target.as_str().to_string()),
            },
            true,
            there,
        );
        // The reply travels back over the question's reply route: `back`
        // after the callee answers, all within Veilid's reply timeout; a
        // lost reply leaves the caller waiting out the timeout.
        let answered = tokio::time::timeout(call_timeout(), async {
            let reply = rx.await;
            // An answer lost past the callee's first hop
            // ([`crate::Fault::AnswerLost`]): the callee answered.
            let lost_on_the_way = {
                let inner = self.net.inner.lock();
                inner.faults.answer_lost.contains(&to)
                    || self.net.lost_in_transit(&inner, to, self.node)
            };
            tokio::time::sleep(back).await;
            if lost_on_the_way || self.pool_failing() {
                return std::future::pending().await;
            }
            reply
        });
        if let Ok(Ok(reply)) = answered.await {
            self.net.answered(self.node);
            self.net.remote_route_answered(self.node, target.as_str());
            if let Some(replacement) = replacement {
                self.net.inner.lock().trace.push(
                    self.node,
                    format!("selected AppCall reply replaced from {to}"),
                );
                return Ok(Some(replacement));
            }
            Ok(Some(reply))
        } else {
            self.net.inner.lock().calls.remove(&call_id);
            Err(PortError::Timeout("app call timed out".into()))
        }
    }
}

#[async_trait::async_trait]
impl AppMessagePort for FakeMessages {
    async fn send(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
    ) -> Result<(), PortError> {
        self.send_over(target, profile, message, None)
            .await
            .map(drop)
    }

    async fn send_if(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
        check: Option<&DispatchCheck<'_>>,
    ) -> Result<bool, PortError> {
        self.send_over(target, profile, message, check).await
    }

    async fn call(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
    ) -> Result<Vec<u8>, PortError> {
        self.call_over(target, profile, message, None)
            .await?
            .ok_or_else(|| PortError::Send("an unchecked call was withheld".into()))
    }

    async fn call_if(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
        check: &DispatchCheck<'_>,
    ) -> Result<Option<Vec<u8>>, PortError> {
        self.call_over(target, profile, message, Some(check)).await
    }

    async fn reply(&self, call_id: AppCallId, message: Vec<u8>) -> Result<(), PortError> {
        check_message_len(&message)?;
        self.net.awake(self.node).await;
        let tx = {
            let mut inner = self.net.inner.lock();
            if inner.faults.detached.contains(&self.node) {
                return Err(not_started());
            }
            let call = inner.calls.remove(&call_id.0);
            if call
                .as_ref()
                .is_some_and(|(route, _)| !inner.routes.contains_key(route))
            {
                return Err(PortError::Send("preferred reply route was released".into()));
            }
            call
        };
        match tx {
            Some((_, tx)) => {
                let _ = tx.send(message);
                Ok(())
            }
            // An expired call's reply is ignored: its waiter is gone
            // (Veilid 0.5.8 `rpc_app_call.rs:162-170`, `RPCError::ignore`), which the API
            // answers `Generic` (`rpc_processor/error.rs:83`) and our port
            // `Send`.
            None => Err(PortError::Send(format!("no call {}", call_id.0))),
        }
    }
}

impl crate::Netsim {
    /// Evict the selected local route for the next matching message or call
    /// and park the failure before returning it to the retrying sender.
    pub fn park_local_message_loss(
        &self,
        from: usize,
        to: usize,
        matches: fn(&[u8]) -> bool,
    ) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (parked, wait) = oneshot::channel();
        let (release, resume) = oneshot::channel();
        self.net.inner.lock().faults.park_local_message_loss.push(
            crate::fault_state::ParkedLocalLoss {
                message: crate::fault_state::AppMatch { from, to, matches },
                parked,
                resume,
            },
        );
        (wait, release)
    }

    /// Hold the next matching app message, or app call question, before
    /// dispatch.
    pub fn hold_next_app_message(&self, from: usize, to: usize, matches: fn(&[u8]) -> bool) {
        self.net
            .inner
            .lock()
            .faults
            .hold_next_app_message
            .push(crate::fault_state::AppMatch { from, to, matches });
    }
}
