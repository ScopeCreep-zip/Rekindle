//! Delivery receipts (plan E2.5, D22; Careless Whisper §VII): a `DmAck`
//! names entries of the peer's DM stream we committed. It goes only to an
//! accepted friend, only after the entry is durably committed and validated
//! as user content (never for typing, presence or control frames; a
//! reaction, edit or delete is not applied before E6.4, so none is
//! acknowledged), coalesced per peer after a uniform 2–10 s random delay
//! from the Host's generator, and held while we are Invisible, then flushed
//! on leaving it. A received `DmAck` is the only source of `delivered`.
//! It is cumulative (register 2026-10-24, Tox `buffer_start`): `through`
//! is our committed cursor on the peer's chain, every entry below it
//! applied, so a later ack covers a lost one; the seqs it lists are the
//! entries committed since the last flush, a resend already held among
//! them (Briar answers every duplicate by acking again).
//! Our read marker (`ReadUpTo`, [`super::receipts`]) rides the same
//! coalescer, delay and Invisible hold.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DirectBody, DmAck, ReadUpTo, MAX_DM_ACK_SEQS};
use rekindle_types::epoch::StreamPlace;
use rekindle_types::friend::FriendshipState;
use rekindle_utils::RandomSource;

use rekindle_sync::stream::DM_STREAM;

use super::{client_id_text, handshake, receipts};
use crate::operations::direct::frame::Opened;
use crate::operations::friend::{state, FriendHost};

/// The coalescing delay's bounds, milliseconds.
pub const ACK_DELAY_MIN_MS: u64 = rekindle_types::message::DM_ACK_DELAY_MIN_MS;
pub const ACK_DELAY_MAX_MS: u64 = rekindle_types::message::DM_ACK_DELAY_MAX_MS;

/// The delay for a uniform `draw` in `[0, MAX - MIN]`.
fn delay_from(draw: u64) -> Duration {
    Duration::from_millis(ACK_DELAY_MIN_MS + draw.min(ACK_DELAY_MAX_MS - ACK_DELAY_MIN_MS))
}

/// A uniform delay in `[ACK_DELAY_MIN_MS, ACK_DELAY_MAX_MS]`.
#[must_use]
pub fn delay(rng: &dyn RandomSource) -> Duration {
    delay_from(rng.below(ACK_DELAY_MAX_MS - ACK_DELAY_MIN_MS + 1))
}

/// The receipts waiting per peer: delivery acknowledgements and our read
/// marker, sent together by one flush.
#[derive(Debug, Default)]
pub struct PendingAcks {
    by_peer: HashMap<String, BTreeSet<StreamPlace>>,
    read_up_to: HashMap<String, StreamPlace>,
    scheduled: HashSet<String>,
    /// Per peer, the newest [`APPLIED_KEPT`] entries we opened: the
    /// digest of the exact frame with its stream place.
    applied: HashMap<String, VecDeque<([u8; 32], StreamPlace)>>,
}

/// How many opened entries per peer an exact copy is matched against: a
/// copy is the peer's re-ask of rows one of our acks named and lost, and
/// one `DmAck` names at most `MAX_DM_ACK_SEQS` seqs, so twice that covers
/// two lost flushes in a row. Memory only: after a restart a copy draws
/// no ack, and the re-ask after the row lands (framed afresh,
/// `dm::outbox::rehint`) is acknowledged as a new arrival.
const APPLIED_KEPT: usize = 2 * MAX_DM_ACK_SEQS;

/// What one flush to a peer sends.
#[derive(Debug, Default, PartialEq, Eq)]
struct Held {
    /// A `DmAck` is owed: these entries, or none past `through` (a
    /// duplicate's re-ack).
    places: Option<BTreeSet<StreamPlace>>,
    read_up_to: Option<StreamPlace>,
}

impl PendingAcks {
    /// Hold the entry at `place` for `peer`; `true` when a flush must be
    /// scheduled (none is).
    fn add(&mut self, peer: &str, place: StreamPlace) -> bool {
        (self.by_peer.entry(peer.to_owned()).or_default()).insert(place);
        self.scheduled.insert(peer.to_owned())
    }

    /// A `DmAck` carrying our cursor alone is owed to `peer` (a chain diff
    /// moved it); `true` when a flush must be scheduled.
    fn add_through(&mut self, peer: &str) -> bool {
        self.by_peer.entry(peer.to_owned()).or_default();
        self.scheduled.insert(peer.to_owned())
    }

    /// The entry at `place` of `peer`'s stream opened from the frame `digest`.
    fn remember(&mut self, peer: &str, digest: [u8; 32], place: StreamPlace) {
        let kept = self.applied.entry(peer.to_owned()).or_default();
        if kept.len() == APPLIED_KEPT {
            kept.pop_front();
        }
        kept.push_back((digest, place));
    }

    /// The place of `peer`'s entry whose frame was exactly `digest`.
    fn applied_place(&self, peer: &str, digest: &[u8; 32]) -> Option<StreamPlace> {
        self.applied
            .get(peer)?
            .iter()
            .find(|(d, _)| d == digest)
            .map(|(_, place)| *place)
    }

    /// Hold our read marker at `place` for `peer` (the latest one wins);
    /// `true` when a flush must be scheduled.
    fn add_read(&mut self, peer: &str, place: StreamPlace) -> bool {
        let marker = self.read_up_to.entry(peer.to_owned()).or_insert(place);
        *marker = (*marker).max(place);
        self.scheduled.insert(peer.to_owned())
    }

    /// The flush for `peer` ran: what it sends, unless it stays held.
    fn take(&mut self, peer: &str, hold: bool) -> Option<Held> {
        self.scheduled.remove(peer);
        if hold {
            return None;
        }
        let held = Held {
            places: self.by_peer.remove(peer),
            read_up_to: self.read_up_to.remove(peer),
        };
        (held != Held::default()).then_some(held)
    }

    fn held_peers(&self) -> Vec<String> {
        let peers: BTreeSet<&String> = self.by_peer.keys().chain(self.read_up_to.keys()).collect();
        peers.into_iter().cloned().collect()
    }

    /// Forget everything (lock).
    pub fn clear(&mut self) {
        self.by_peer.clear();
        self.read_up_to.clear();
        self.scheduled.clear();
        self.applied.clear();
    }
}

/// The client id of `body` when it is user content we acknowledge.
#[must_use]
pub fn acknowledged_id(body: &DirectBody) -> Option<String> {
    match body {
        DirectBody::DmText(text) => Some(client_id_text(&text.client_id)),
        DirectBody::StreamRecord(r) => Some(super::stream::stream_record_client_id(&r.record_key)),
        _ => None,
    }
}

/// Whether `body`, as an entry of a peer's DM stream, is one we
/// acknowledge: user content and its `StreamRecord` ([`acknowledged_id`]),
/// or a control frame that rides an accepted friend's DM chain (plan RV2c,
/// [`super::friend_control::on_chain`]). A control entry applied from its
/// hint steps the cursor like a message (D23), or the chain's next entries
/// sit past a gap only a chain diff fills, and the friend's `through`
/// stalls below it.
fn acknowledged(body: &DirectBody) -> bool {
    acknowledged_id(body).is_some() || super::friend_control::on_chain(body.type_id())
}

/// `body` from `from`, the entry at `stream_place` of their stream and
/// `chain_seq` of their chain (0: none), was committed: record it received, step our
/// cursor on their chain ([`step_cursor`]) and schedule its acknowledgement.
pub(crate) async fn committed(
    host: &dyn FriendHost,
    from: &str,
    body: &DirectBody,
    stream_place: Option<StreamPlace>,
    chain_seq: u64,
) {
    if !acknowledged(body) {
        return;
    }
    // A control entry carries no client id to record; its stream seq and
    // chain seq are acknowledged all the same.
    if let Some(client_id) = acknowledged_id(body) {
        match host.outbox() {
            Ok(outbox) => {
                if let Err(e) = outbox.receive(from, &client_id).await {
                    tracing::warn!(from = %from, error = %e, "received entry not recorded");
                }
            }
            Err(e) => tracing::debug!(error = %e, "no outbox: entry not recorded"),
        }
    }
    let Some(place) = stream_place.filter(|_| accepted(host, from)) else {
        return;
    };
    step_cursor(host, from, chain_seq).await;
    let first = host.stores().acks.lock().add(from, place);
    if first {
        schedule(host, from);
    }
}

/// A chain diff of `from`'s stream applied entries or stored a gap, so our
/// cursor on them moved (live finding 76b: a diff that applied hints held
/// past a gap sent no ack, and the sender re-asked rows the cursor already
/// covered): a `DmAck` carrying the new `through` follows, after the same
/// coalescing delay, joined with any seqs already held.
pub(crate) fn cursor_moved(host: &dyn FriendHost, from: &str) {
    if !accepted(host, from) {
        return;
    }
    let first = host.stores().acks.lock().add_through(from);
    if first {
        schedule(host, from);
    }
}

/// The digest an exact copy of a frame is matched by: BLAKE3 of the
/// whole frame (header, ciphertext and the wire kind).
#[must_use]
pub(crate) fn digest(bytes: &[u8]) -> [u8; 32] {
    blake3::hash(bytes).into()
}

/// `opened` came from the frame `digest`: an entry of its sender's stream
/// that we acknowledge is remembered, so an exact copy of it is
/// acknowledged again ([`duplicate`]).
pub(crate) fn opened(host: &dyn FriendHost, opened: &Opened, digest: [u8; 32]) {
    if let Some(place) = opened.stream_place.filter(|_| acknowledged(&opened.body)) {
        host.stores()
            .acks
            .lock()
            .remember(&opened.sender_hex, digest, place);
    }
}

/// A copy, `digest`, of a frame claiming `from` that the ratchet or replay
/// cache already saw: their ack of it may be lost, so an exact copy of an
/// entry of theirs we opened is acknowledged again by its own stream seq
/// (register 2026-10-24, Briar `DatabaseComponentImpl.java#L961-997` acks
/// the message id), after the same 2–10 s coalescing delay. A copy that
/// matches nothing we opened (a header seen with another ciphertext, a
/// replayed page with its kind rewritten) draws no ack, and only an
/// accepted friend is answered.
pub(crate) fn duplicate(host: &dyn FriendHost, from: &str, digest: &[u8; 32]) {
    if !accepted(host, from) {
        return;
    }
    let first = {
        let mut acks = host.stores().acks.lock();
        let Some(place) = acks.applied_place(from, digest) else {
            return tracing::debug!(from = %from, "duplicate matches no entry we opened: no ack");
        };
        acks.add(from, place)
    };
    if first {
        schedule(host, from);
    }
}

/// D23's receiver rule on an applied entry's chain seq
/// (`repo::stream_cursors::step`), whatever path brought it; a gap is held
/// for the chain diff the hint started, and a seq applied past it is
/// remembered, so the cursor absorbs it when the gap fills (E2.5i R1-3).
/// So `DmAck.through`, the cursor read at the flush, is the highest
/// contiguous chain seq applied by any path.
async fn step_cursor(host: &dyn FriendHost, from: &str, chain_seq: u64) {
    if chain_seq == 0 {
        return;
    }
    let Ok(owner) = state::owner(host) else {
        return;
    };
    let (writer, now) = (from.to_owned(), host.clock().now_ms_i64());
    let stepped = state::db_call!(host, "step the chain cursor", move |conn| {
        rekindle_db::repo::stream_cursors::step(conn, &owner, DM_STREAM, &writer, chain_seq, now)
    })
    .await;
    match stepped {
        Ok(at) if chain_seq > at + 1 => {
            tracing::debug!(from = %from, chain_seq, cursor = at, "applied past a gap: remembered, the gap held for the diff");
        }
        Ok(_) => {}
        Err(e) => tracing::debug!(from = %from, error = %e, "chain cursor not stepped"),
    }
}

/// Whether `peer` is an accepted friend (never a pending, blocked or
/// unknown one): the only peer a receipt goes to.
pub(crate) fn accepted(host: &dyn FriendHost, peer: &str) -> bool {
    state::friend(host, peer).is_some_and(|f| f.friendship_state == FriendshipState::Accepted)
}

/// Hold our read marker at `place` for `peer` on the coalescer.
pub(crate) fn hold_read(host: &dyn FriendHost, peer: &str, place: StreamPlace) {
    let first = host.stores().acks.lock().add_read(peer, place);
    if first {
        schedule(host, peer);
    }
}

/// Flush `peer` after the coalescing delay.
fn schedule(host: &dyn FriendHost, peer: &str) {
    let (owned, peer, wait) = (host.owned(), peer.to_owned(), delay(host.rng()));
    tracing::debug!(
        hold_ms = wait.as_millis(),
        "dm receipts: coalescing hold started"
    );
    host.scope().spawn_or_drop("dm receipts", async move {
        tokio::time::sleep(wait).await;
        flush(owned.as_ref(), &peer).await;
    });
}

/// Send `peer`'s waiting receipts, unless we are Invisible.
async fn flush(host: &dyn FriendHost, peer: &str) {
    let invisible = host.invisible();
    let Some(held) = host.stores().acks.lock().take(peer, invisible) else {
        return;
    };
    let mut bodies = match held.places {
        Some(places) => acks(
            &places.into_iter().collect::<Vec<_>>(),
            cursor(host, peer).await,
        ),
        None => Vec::new(),
    };
    // The marker is checked again as it leaves: the setting or the
    // friendship may have changed while it waited.
    if let Some(place) = held.read_up_to {
        if receipts::may_send(host, peer).await {
            bodies.push(DirectBody::ReadUpTo(ReadUpTo { place }));
        }
    }
    tracing::debug!(
        receipts = bodies.len(),
        "dm receipts: hold ended, receipts committing"
    );
    for body in &bodies {
        handshake::enqueue_receipt(host, peer, body).await;
    }
}

/// The `DmAck`s for the entries at `places` (in order) and our cursor
/// `through`: one per epoch and `MAX_DM_ACK_SEQS` seqs of it, or one carrying
/// `through` alone (a duplicate's re-ack); none when there is nothing to
/// name.
pub(super) fn acks(places: &[StreamPlace], through: u64) -> Vec<DirectBody> {
    if places.is_empty() {
        return (through > 0)
            .then(|| {
                DirectBody::DmAck(DmAck {
                    stream_seqs: Vec::new(),
                    stream_epoch: None,
                    through,
                })
            })
            .into_iter()
            .collect();
    }
    places
        .chunk_by(|a, b| a.epoch == b.epoch)
        .flat_map(|epoch| epoch.chunks(MAX_DM_ACK_SEQS))
        .map(|chunk| {
            DirectBody::DmAck(DmAck {
                stream_seqs: chunk.iter().map(|place| place.seq).collect(),
                stream_epoch: chunk.first().map(|place| place.epoch),
                through,
            })
        })
        .collect()
}

/// Our committed cursor on `peer`'s chain (`stream_cursors`, advanced only
/// after an entry is applied): a `DmAck`'s `through`; 0 when unread.
pub(super) async fn cursor(host: &dyn FriendHost, peer: &str) -> u64 {
    let Ok(owner) = state::owner(host) else {
        return 0;
    };
    let writer = peer.to_owned();
    let read = state::db_call!(host, "read the ack cursor", move |conn| {
        rekindle_db::repo::stream_cursors::get(conn, &owner, DM_STREAM, &writer)
    })
    .await;
    read.unwrap_or_else(|e| {
        tracing::debug!(to = %peer, error = %e, "ack cursor not read");
        0
    })
}

/// We left Invisible: send every acknowledgement held meanwhile.
pub async fn flush_held(host: &dyn FriendHost) {
    let peers = host.stores().acks.lock().held_peers();
    for peer in peers {
        flush(host, &peer).await;
    }
}

/// `from` acknowledged entries of our stream to them.
pub(crate) async fn on_ack(host: &dyn FriendHost, from: &str, ack: &DmAck) {
    match host.outbox() {
        Ok(outbox) => {
            let ingested = ingest(outbox.as_ref(), from, ack).await;
            tracing::debug!(from = %from, through = ack.through,
                through_raised = ingested.through_raised, covered = ?ack.stream_seqs,
                settled = ?ingested.settled, unmatched = ?ingested.unmatched, "DmAck ingested");
        }
        Err(e) => tracing::debug!(error = %e, "DmAck with no outbox"),
    }
}

/// What one `DmAck` settled.
#[derive(Debug, Default, PartialEq, Eq)]
struct Ingested {
    /// The seqs it named that settled a row or raised an echo.
    settled: Vec<u64>,
    /// The seqs it named that found neither: already settled (a re-ack)
    /// or never ours.
    unmatched: Vec<u64>,
    /// How many entries its `through` raised beyond those.
    through_raised: usize,
}

/// Apply `ack` from `from`: the seqs it names first, then `through`.
/// `through` covers most of them, and applied first it left each named seq
/// finding no row and no echo to raise, logged `unmatched` though it was
/// delivered (E2.5i R2-3, R2-6).
async fn ingest(outbox: &dyn super::outbox::DmOutbox, from: &str, ack: &DmAck) -> Ingested {
    let mut out = Ingested::default();
    // An ack that names entries carries their epoch (its codec refuses one
    // without); one that names none has only its `through`.
    if let Some(epoch) = ack.stream_epoch {
        for &seq in &ack.stream_seqs {
            match outbox.acknowledge(from, StreamPlace { epoch, seq }).await {
                Ok(true) => out.settled.push(seq),
                Ok(false) => out.unmatched.push(seq),
                Err(e) => tracing::warn!(from = %from, error = %e, "DmAck not applied"),
            }
        }
    }
    if ack.through > 0 {
        match outbox.acknowledge_chain_through(from, ack.through).await {
            Ok(n) => out.through_raised = n,
            Err(e) => tracing::warn!(from = %from, error = %e, "DmAck through not applied"),
        }
    }
    out
}

#[cfg(test)]
#[path = "ack_ingest_tests.rs"]
mod ingest_tests;

#[cfg(test)]
#[path = "ack_tests.rs"]
mod tests;
