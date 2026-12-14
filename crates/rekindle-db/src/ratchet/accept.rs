//! Accepting a peer's PreKeyInit (plan E2.4 B8, E2.5h; ruling Q1), with
//! the admission an `Admit` judges before anything is stored (defect 83).

use rekindle_crypto::signal::{PreKeyInit, SessionRecord};
use rekindle_crypto::CryptoError;
use rusqlite::Connection;

use super::{
    admitted, ended, load, record_inbound, store, Accepted, Admit, InboundMetadata, LocalParty,
    PeerAddress, RatchetError, Verdict,
};
use crate::prekeys;
use crate::repo::{identity_text, signal_identities};
use crate::Db;

/// Whether a PreKeyInit may replace an established session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reinitiation {
    /// No: a first contact, or a content kind opening a session after a
    /// rotation. Over an established session it is
    /// [`RatchetError::EstablishedSession`].
    Refused,
    /// Yes: the init answers a session reset we asked for (B11).
    Requested,
    /// Yes: the init is the `FriendAccept` of a friendship the user asked
    /// for (the friend gate admits it only from a peer we sent a request
    /// to, or befriended), so a session kept from an ended friendship does
    /// not refuse it (plan E2.5h: removal never deletes sessions).
    Befriended,
}

/// Accept `peer`'s PreKeyInit (plan E2.4 B8, E2.5h). An init whose base key
/// is a session's we hold is decrypted by that session in place, with no
/// prekey consumed. Otherwise the order is: build the session from the
/// prekeys it names and decrypt its first message without touching the
/// record; commit it (active or archived, the crossing tiebreak); the
/// ML-KEM replay gate; the identity; store the session; consume the
/// one-time keys and refill the slot; record the plaintext in
/// `unprocessed` as `type_id`. All of it is one transaction, so a failure
/// stores nothing. The commit truncates the WAL (`crate::erase`): the
/// erased one-time secrets and any session evicted from the archive must
/// not linger in `-wal` frames.
///
/// # Errors
/// See [`RatchetError`]:
/// - an init for a session we hold whose message was already decrypted is
///   [`CryptoError::DuplicateMessage`] (B4), dropped silently;
/// - an init under another identity than `peer`'s is
///   [`CryptoError::IdentityAddressMismatch`];
/// - a new session over an established one, unless `reinit` allows it or
///   it is the losing side of a crossing (kept archived, its first message
///   delivered: Sesame §3), is [`RatchetError::EstablishedSession`] (ruling
///   Q1: nothing re-initiates silently);
/// - a consumed, unknown or archived prekey is
///   [`RatchetError::UnknownPrekey`] (B5);
/// - a last-resort-only init seen before is
///   [`RatchetError::ReplayedLastResortInit`] (B9), dropped silently. It is
///   judged after the first message decrypts, so an unauthenticated init
///   cannot probe the replay set;
/// - a message `admit` defers is [`RatchetError::Deferred`], and one it
///   consumes is [`RatchetError::Stale`]: either way nothing is stored, no
///   prekey is used and nothing is recorded. Over an established session
///   the init's first message is decrypted from the prekeys it names
///   without consuming them, only to ask `admit`: any message it neither
///   defers nor consumes is still [`RatchetError::EstablishedSession`].
pub async fn accept_init(
    db: &Db,
    local: &LocalParty,
    peer: &PeerAddress,
    init: PreKeyInit,
    reinit: Reinitiation,
    ad_extra: &[u8],
    type_id: u16,
    admit: Option<Admit>,
) -> Result<Accepted, RatchetError> {
    let (local, peer, ad_extra) = (local.clone(), peer.clone(), ad_extra.to_vec());
    super::tx::binding_transaction(db, local.owner(), peer.clone(), move |conn| {
        let owner = local.owner();
        let record = load(conn, &owner, &peer)?;
        if init.identity_key != peer.identity {
            return Err(CryptoError::IdentityAddressMismatch {
                address: hex::encode(peer.identity),
            }
            .into());
        }
        if record.has_base_key(&init.base_key) {
            let (next, plaintext) =
                record.receive_known_init(&init, &ad_extra, local.now_ms, local.rng.as_ref())?;
            admitted(admit.as_ref(), &plaintext, true)?;
            store(conn, &owner, &peer, &next, local.now_ms)?;
            let mut inbound = record_inbound(
                conn,
                &local,
                &peer,
                &init.message,
                InboundMetadata {
                    type_id,
                    received_at: local.now_ms,
                },
                plaintext,
            )?;
            inbound.ended_session = ended(&record, &next);
            return Ok(Accepted {
                inbound,
                refills: Vec::new(),
            });
        }
        // Over an established session, only the losing side of a crossing
        // is kept, archived (Sesame §3; `SessionRecord::loses_crossing`);
        // any other init would replace it unasked (ruling Q1).
        let crossing = reinit == Reinitiation::Refused && record.is_established();
        if crossing && !record.loses_crossing(&init.base_key) {
            return Err(refused_over_established(
                conn,
                &local,
                &record,
                &init,
                &ad_extra,
                admit.as_ref(),
            ));
        }
        // A reset's init answers our stored request, consumed in this
        // transaction (plan audit D-4).
        if reinit == Reinitiation::Requested
            && !crate::repo::session_reset_requests::take(
                conn,
                &identity_text(&owner),
                &identity_text(&peer.identity),
            )?
        {
            return Err(RatchetError::UnrequestedReset);
        }
        let secrets = prekeys::responder_secrets(conn, &owner, &init)?;
        let keys = secrets.keys(&local.identity);
        let (next, plaintext) = if crossing {
            record.archive_from_init(&init, &keys, &ad_extra, local.now_ms, local.rng.as_ref())
        } else {
            record.insert_from_init(&init, &keys, &ad_extra, local.now_ms, local.rng.as_ref())
        }?;
        admitted(admit.as_ref(), &plaintext, true)?;
        if prekeys::is_last_resort_only(&init) && prekeys::lr_init_seen(conn, &owner, &init)? {
            return Err(RatchetError::ReplayedLastResortInit);
        }
        prekeys::record_lr_init(conn, &owner, &init, local.now_ms)?;
        signal_identities::ensure(conn, &owner, &peer.identity)?;
        store(conn, &owner, &peer, &next, local.now_ms)?;
        let consumed = prekeys::consume_one_time(conn, &owner, &init, local.now_ms)?;
        let owner_text = identity_text(&owner);
        let refills = consumed
            .into_iter()
            .map(|subkey| prekeys::fill_slot(conn, &owner_text, &local, subkey))
            .collect::<Result<_, _>>()?;
        let mut inbound = record_inbound(
            conn,
            &local,
            &peer,
            &init.message,
            InboundMetadata {
                type_id,
                received_at: local.now_ms,
            },
            plaintext,
        )?;
        inbound.ended_session = ended(&record, &next);
        Ok(Accepted { inbound, refills })
    })
    .await
}

/// Why an init over our established session is refused: deferred or
/// consumed unopened when `admit` so judges its first message (decrypted
/// from the prekeys it names, nothing consumed or stored), else ruling Q1's
/// [`RatchetError::EstablishedSession`], as it is with no `admit` or when
/// the message does not open.
fn refused_over_established(
    conn: &Connection,
    local: &LocalParty,
    record: &SessionRecord,
    init: &PreKeyInit,
    ad_extra: &[u8],
    admit: Option<&Admit>,
) -> RatchetError {
    let Some(admit) = admit else {
        return RatchetError::EstablishedSession;
    };
    let Ok(secrets) = prekeys::responder_secrets(conn, &local.owner(), init) else {
        return RatchetError::EstablishedSession;
    };
    let keys = secrets.keys(&local.identity);
    match record.insert_from_init(init, &keys, ad_extra, local.now_ms, local.rng.as_ref()) {
        Ok((_, plaintext)) => match admit(&plaintext) {
            Verdict::Defer => RatchetError::Deferred,
            Verdict::Consume => RatchetError::Stale,
            Verdict::Admit => RatchetError::EstablishedSession,
        },
        Err(_) => RatchetError::EstablishedSession,
    }
}

#[cfg(test)]
#[path = "admit_tests.rs"]
mod tests;
