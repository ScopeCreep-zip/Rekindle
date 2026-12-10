//! The receipts we sent one-way into a peer's route, kept until the peer
//! publishes another (plan E2.5, D22). A `DmAck` or `ReadUpTo` is a
//! statement: Veilid takes it locally even into a route that is dead at
//! its owner, so its outbox row settles `sent` with nothing to say it
//! arrived. A lost `DmAck` is recovered by the peer's re-hint of the
//! entries it names (`dm::outbox::rehint`); a lost read marker is not,
//! since the peer consumes it once. The owner's evidence that its route
//! died is its new publication, so a verified change of the peer's
//! published route sends again, into the new one, the receipts that went
//! into the old one. Both are state statements (a `DmAck` names seqs and
//! our cursor, a `ReadUpTo` a position), so a second copy is idempotent.
//!
//! Bounded per peer: the receipts sent into its current route only (a new
//! route starts the record afresh), the newest read marker, and at most
//! [`SEQS_KEPT`] acknowledged seqs; a seq dropped past the bound is still
//! recovered by the peer's re-hint. The record is memory only: after a
//! restart between the send and the peer's new publication a lost read
//! marker stays lost until we send a newer one.

use std::collections::{BTreeSet, HashMap};

use rekindle_codec::capnp_codec::direct::{DirectBody, MAX_DM_ACK_SEQS};

use super::{ack, handshake, receipts};
use crate::operations::friend::FriendHost;

/// The acknowledged seqs kept per peer: two full `DmAck`s.
const SEQS_KEPT: usize = 2 * MAX_DM_ACK_SEQS;

/// Per peer, the receipts sent into its current route.
#[derive(Debug, Default)]
pub struct SentReceipts {
    by_peer: HashMap<String, Sent>,
}

/// The receipts sent to one peer into `route`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Sent {
    route: Vec<u8>,
    /// A `DmAck` went: these seqs (a cursor-only ack names none).
    acked: Option<BTreeSet<u64>>,
    read_up_to: Option<u64>,
}

impl SentReceipts {
    /// `body`, a receipt, went to `peer` into `route`.
    fn record(&mut self, peer: &str, route: &[u8], body: &DirectBody) {
        let sent = self.by_peer.entry(peer.to_owned()).or_default();
        if sent.route != route {
            *sent = Sent {
                route: route.to_vec(),
                ..Sent::default()
            };
        }
        match body {
            DirectBody::DmAck(ack) => {
                let seqs = sent.acked.get_or_insert_with(BTreeSet::new);
                seqs.extend(ack.stream_seqs.iter().copied());
                while seqs.len() > SEQS_KEPT {
                    seqs.pop_first();
                }
            }
            DirectBody::ReadUpTo(read) => {
                sent.read_up_to = sent.read_up_to.max(Some(read.stream_seq));
            }
            _ => {}
        }
    }

    /// `peer` published `route`: the receipts sent into another, taken.
    fn take_superseded(&mut self, peer: &str, route: &[u8]) -> Option<Sent> {
        if self.by_peer.get(peer)?.route == route {
            return None;
        }
        self.by_peer.remove(peer)
    }
}

/// `body` went to `peer` into `route` (a receipt row settled `sent`).
pub(super) fn record(host: &dyn FriendHost, peer: &str, route: &[u8], body: &DirectBody) {
    host.stores()
        .sent_receipts
        .lock()
        .record(peer, route, body);
}

/// `peer`'s published route was verified as `route`: the receipts sent
/// into an earlier one are queued again (see the module doc). Called on
/// the session scope from a profile watch or a profile read.
pub fn publication_changed(host: &dyn FriendHost, peer: &str, route: &[u8]) {
    let Some(sent) = host
        .stores()
        .sent_receipts
        .lock()
        .take_superseded(peer, route)
    else {
        return;
    };
    let (owned, peer) = (host.owned(), peer.to_owned());
    host.scope()
        .spawn_or_drop("dm receipts after a new route", async move {
            let host = owned.as_ref();
            let mut bodies = match sent.acked {
                Some(seqs) => ack::acks(
                    &seqs.into_iter().collect::<Vec<_>>(),
                    ack::cursor(host, &peer).await,
                ),
                None => Vec::new(),
            };
            if let Some(stream_seq) = sent.read_up_to {
                if receipts::may_send(host, &peer).await {
                    bodies.push(DirectBody::ReadUpTo(
                        rekindle_codec::capnp_codec::direct::ReadUpTo { stream_seq },
                    ));
                }
            }
            tracing::debug!(
                receipts = bodies.len(),
                "receipts sent into a superseded route queued again"
            );
            for body in &bodies {
                handshake::enqueue_receipt(host, &peer, body).await;
            }
        });
}

#[cfg(test)]
#[path = "sent_receipts_tests.rs"]
mod tests;
