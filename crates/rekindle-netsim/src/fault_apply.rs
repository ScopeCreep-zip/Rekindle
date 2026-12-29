//! How the simulator puts a [`Fault`] in force: what each one writes into
//! the fault state, and what it does at once.

use super::{pair, toggle, Netsim, PortEvent};
use crate::fault_state::{AppMatch, AppReplyReplacement, LaggingGets};
use crate::faults::Fault;
use crate::records::GET_COUNT;

impl Netsim {
    /// Put `fault` in force.
    pub fn fault(&self, fault: Fault) {
        match fault {
            Fault::TryAgain { node, calls } => {
                self.net.inner.lock().faults.try_again.insert(node, calls);
            }
            Fault::WriteTryAgainOnce { node, of } => {
                let mut inner = self.net.inner.lock();
                inner.faults.write_try_again.insert((node, of));
            }
            Fault::DhtOffline { node, offline } => {
                toggle(&mut self.net.inner.lock().faults.dht_offline, node, offline);
            }
            Fault::WriteFails { node, of } => {
                self.net
                    .inner
                    .lock()
                    .faults
                    .write_limits
                    .insert((node, of), 0);
            }
            Fault::WriteStalls { node, of, stall } => {
                self.net
                    .inner
                    .lock()
                    .faults
                    .write_stalls
                    .insert((node, of), stall);
            }
            Fault::WritePartial {
                node,
                of,
                accepting,
            } => {
                assert!(
                    (1..GET_COUNT).contains(&accepting),
                    "a partial write is accepted by 0 < k < get_value_count replicas"
                );
                self.net
                    .inner
                    .lock()
                    .faults
                    .write_limits
                    .insert((node, of), accepting);
            }
            Fault::Partition { a, b } => {
                let mut inner = self.net.inner.lock();
                for x in &a {
                    for y in &b {
                        inner.faults.partitions.insert(pair(*x, *y));
                    }
                }
            }
            Fault::Heal => self.heal(),
            Fault::DropMessages { per_mille } => {
                self.net.inner.lock().faults.drop_per_mille = per_mille.min(1000);
            }
            Fault::DropNextApp { from, to, matches } => {
                self.net
                    .inner
                    .lock()
                    .faults
                    .drop_next_app
                    .push(AppMatch { from, to, matches });
            }
            Fault::DropApps { from, to, matches } => {
                let rules = &mut self.net.inner.lock().faults.drop_apps;
                match matches {
                    Some(matches) => rules.push(AppMatch { from, to, matches }),
                    None => rules.retain(|rule| rule.from != from || rule.to != to),
                }
            }
            Fault::ReplaceNextAppReply {
                from,
                to,
                matches,
                reply,
            } => {
                self.net
                    .inner
                    .lock()
                    .faults
                    .replace_next_app_reply
                    .push(AppReplyReplacement {
                        from,
                        to,
                        matches,
                        reply,
                    });
            }
            Fault::DropFrom { node, per_mille } => {
                let drop_from = &mut self.net.inner.lock().faults.drop_from;
                if per_mille == 0 {
                    drop_from.remove(&node);
                } else {
                    drop_from.insert(node, per_mille.min(1000));
                }
            }
            Fault::Unanswered { node, unanswered } => {
                toggle(
                    &mut self.net.inner.lock().faults.unanswered,
                    node,
                    unanswered,
                );
            }
            Fault::AnswerLost { node, lost } => {
                toggle(&mut self.net.inner.lock().faults.answer_lost, node, lost);
            }
            Fault::CallHangs { node, hangs } => {
                toggle(&mut self.net.inner.lock().faults.hung, node, hangs);
            }
            Fault::CallStalls { node, stall } => {
                let stalls = &mut self.net.inner.lock().faults.call_stall;
                match stall {
                    Some(stall) => stalls.insert(node, stall),
                    None => stalls.remove(&node),
                };
            }
            Fault::SendHangs { node, hangs } => {
                toggle(&mut self.net.inner.lock().faults.send_hung, node, hangs);
            }
            Fault::MessageDelays { node, extra } => {
                let delays = &mut self.net.inner.lock().faults.message_delay;
                match extra {
                    Some(extra) => delays.insert(node, extra),
                    None => delays.remove(&node),
                };
            }
            Fault::ClockSkew { node, ms } => {
                if let Some(clock) = self.clocks.lock().get(node) {
                    clock.set_skew_ms(ms);
                }
                if let Some(slot) = self.net.inner.lock().nodes.get_mut(node) {
                    slot.skew_ms = ms;
                }
            }
            Fault::MinSeqnum {
                node,
                key,
                min_seqnum,
            } => {
                let min_seqnums = &mut self.net.inner.lock().faults.min_seqnums;
                match min_seqnum {
                    Some(seq) => min_seqnums.insert((node, key), seq),
                    None => min_seqnums.remove(&(node, key)),
                };
            }
            Fault::GetsFromLaggingReplica {
                node,
                key,
                subkey,
                count,
            } => {
                let value = self
                    .network_get(&key, subkey)
                    .expect("establish the replica's value before arming the fault");
                self.net.inner.lock().faults.lagging_gets.insert(
                    (node, key, subkey),
                    LaggingGets {
                        value,
                        remaining: count,
                    },
                );
            }
            Fault::DropValueChanges { node, key, drop } => {
                let changes = &mut self.net.inner.lock().faults.drop_value_changes;
                if drop {
                    changes.insert((node, key));
                } else {
                    changes.remove(&(node, key));
                }
            }
            Fault::WatchDeath { node, key } => self.net.kill_watch(node, &key),
            Fault::RouteDeath { node } => self.kill_routes(node),
            Fault::RouteSilentDeath { node, class } => self.net.silence_route(node, class),
            Fault::OutsideDead { node, class } => self.net.kill_outside(node, class),
            Fault::RemoteTestLost {
                importer,
                owner,
                class,
            } => self.net.lose_remote_test(importer, owner, class),
            Fault::AllocationTestFails {
                node,
                class,
                failing,
            } => {
                let set = &mut self.net.inner.lock().faults.allocation_test_fails;
                if failing {
                    set.insert((node, class));
                } else {
                    set.remove(&(node, class));
                }
            }
            Fault::RouteLinkFailure { node } => {
                self.net.inner.lock().faults.link_failure.insert(node);
            }
            Fault::PeerInfoChanged { node } => {
                let mut inner = self.net.inner.lock();
                for route in inner.routes.values_mut().filter(|route| route.node == node) {
                    route.published = false;
                }
            }
            Fault::PoolRouteEvicted { node, attempts } => {
                let mut inner = self.net.inner.lock();
                if attempts == 0 {
                    inner.faults.pool_evictions.remove(&node);
                } else {
                    inner.faults.pool_evictions.insert(node, attempts);
                }
            }
            Fault::PoolRoutesFail { node, failing } => {
                toggle(
                    &mut self.net.inner.lock().faults.pool_failing,
                    node,
                    failing,
                );
            }
            Fault::LoopbackFailures { node, class } => self.net.break_route(node, class),
            Fault::RouteDead { node, id } => self.net.kill_route(node, &id),
            Fault::UdpBlocked { node, blocked } => self.net.block_udp(node, blocked),
            Fault::UnprovenUnorderedHops { node, unproven } => {
                toggle(
                    &mut self.net.inner.lock().faults.unproven_unordered,
                    node,
                    unproven,
                );
            }
            Fault::Stall { node, ms } => self.stall(node, std::time::Duration::from_millis(ms)),
            Fault::Detach { node, detached } => self.detach(node, detached),
            Fault::InternetReady { node, ready } => self.internet_ready(node, ready),
            Fault::ReplicaChurn { key, count } => self.churn(&key, count),
            Fault::Sleep { node, asleep } => {
                if let Some(clock) = self.clocks.lock().get(node) {
                    clock.freeze(asleep);
                }
                toggle(&mut self.net.inner.lock().faults.asleep, node, asleep);
                self.net.sleep_changed();
            }
        }
    }

    fn heal(&self) {
        let unready: Vec<usize> = {
            let mut inner = self.net.inner.lock();
            inner.faults.partitions.clear();
            inner.faults.dht_offline.clear();
            inner.faults.write_limits.clear();
            inner.faults.write_try_again.clear();
            let mut nodes: Vec<usize> = inner.faults.not_ready.iter().copied().collect();
            nodes.sort_unstable();
            nodes
        };
        for node in unready {
            self.internet_ready(node, true);
        }
    }

    /// The node's routes die: it hears `dead_routes`; no importer hears
    /// (Veilid tells an importer only of its own cache, [`crate::routes`]).
    fn kill_routes(&self, node: usize) {
        let dead: Vec<String> = {
            let mut inner = self.net.inner.lock();
            let dead: Vec<String> = inner
                .routes
                .iter()
                .filter(|(_, r)| r.node == node)
                .map(|(id, _)| id.clone())
                .collect();
            for id in &dead {
                inner.routes.remove(id);
            }
            // Veilid's own value-changed route dies with them.
            if let Some(slot) = inner.nodes.get_mut(node) {
                slot.route_epoch += 1;
            }
            dead
        };
        self.net.send(
            node,
            node,
            "RouteChange",
            PortEvent::RouteChange {
                dead,
                dead_remote: Vec::new(),
            },
            false,
        );
    }
}
