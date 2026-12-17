//! A decrypted 1:1 message, recorded in `unprocessed` by its ratchet
//! step, opened as its kind (plan audit G10).

use rekindle_codec::capnp_codec::direct::{DmContent, DmTypeId};
use rekindle_crypto::CryptoError;
use rekindle_db::ratchet::{self, RatchetError};

use super::frame::{decode_body, delete_unprocessed, ratchet_dropped, Dropped, Opened};
use crate::operations::friend::FriendHost;

/// A decrypted message recorded in `unprocessed`, opened as `type_id`; a
/// row whose content or body does not decode is deleted (plan audit G10),
/// since no replay will ever apply it.
pub(super) fn recorded(
    host: &dyn FriendHost,
    sender: [u8; 32],
    sender_hex: String,
    type_id: DmTypeId,
    inbound: Result<ratchet::Inbound, RatchetError>,
    opened_by_init: Option<[u8; 32]>,
) -> Result<Opened, Dropped> {
    let inbound = match inbound {
        Ok(inbound) => inbound,
        Err(error) if type_id.is_ring_transaction() => {
            tracing::debug!(operation = ?type_id, outcome = "ratchet rejected", "group ring");
            return Err(ratchet_dropped(&error));
        }
        Err(RatchetError::Crypto(CryptoError::DuplicateMessage)) => {
            tracing::debug!(from = %sender_hex, ?type_id, "dropping duplicate 1:1 message");
            return Err(Dropped::Duplicate {
                from: sender_hex.clone(),
                nonce: None,
            });
        }
        Err(RatchetError::Deferred) => {
            tracing::debug!(peer_tag = %rekindle_utils::log_scrub::tag(&sender_hex), ?type_id,
                "a group key frame for an admission we do not hold yet; answered later");
            return Err(Dropped::NotYet);
        }
        Err(RatchetError::Stale) => {
            tracing::debug!(
                ?type_id,
                "a group key frame of an ended admission; consumed unopened"
            );
            return Err(Dropped::Stale);
        }
        Err(e) => {
            tracing::warn!(from = %sender_hex, ?type_id, error = %e, "dropping 1:1 message: ratchet step failed");
            return Err(ratchet_dropped(&e));
        }
    };
    debug_assert_eq!(inbound.key.peer_identity, sender);
    if inbound.ended_session && !type_id.is_ring_transaction() {
        crate::operations::prekeys::session_ended(host, &sender_hex);
    }
    let content = match DmContent::decode(&inbound.plaintext) {
        Ok(content) => content,
        Err(e) => {
            if type_id.is_ring_transaction() {
                tracing::debug!(operation = ?type_id, outcome = "invalid content", "group ring");
            } else {
                tracing::warn!(from = %sender_hex, error = %e, "dropping 1:1 message: content does not decode");
            }
            delete_unprocessed(host, inbound.key);
            return Err(Dropped::Refused);
        }
    };
    let Some(body) = decode_body(&sender_hex, type_id, &content.payload) else {
        delete_unprocessed(host, inbound.key);
        return Err(Dropped::Refused);
    };
    Ok(Opened {
        sender_hex,
        type_id,
        sent_at_ms: content.sent_at_ms,
        stream_seq: content.stream_seq,
        chain_seq: content.chain_seq,
        body,
        unprocessed: Some(inbound.key),
        nonce: None,
        held: false,
        init_base_key: opened_by_init,
    })
}
