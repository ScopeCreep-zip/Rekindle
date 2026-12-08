//! Invite redemptions: a request written once into the inviter's request
//! inbox, as the invite's one-time writer, through the handshake stream.

use rekindle_codec::capnp_codec::direct::DmTypeId;

use super::super::outbox::Attempt;
use super::super::send::Framed;
use super::{client_id, commit, encode};
use crate::operations::friend::{FriendError, FriendHost};

/// Commit an invite's redemption to our handshake stream to `to`, the
/// inviter: `frame` (our sealed request) written into the inbox
/// `record_key` as its one-time `writer` by the outbox. It returns once
/// the row is stored.
///
/// # Errors
/// The row could not be stored.
pub async fn enqueue_inbox(
    host: &dyn FriendHost,
    to: &str,
    record_key: &str,
    writer: &str,
    frame: Vec<u8>,
) -> Result<String, FriendError> {
    let payload = encode(&Framed::Inbox {
        record_key: record_key.to_owned(),
        writer: writer.to_owned(),
        frame,
    })?;
    commit(host, to, client_id(host, DmTypeId::FriendRequest), payload).await
}

/// The reason an inbox write fails with when the inbox already holds
/// another requester's request.
pub const INBOX_TAKEN: &str = "the invite was already used";

/// One write of an invite's redemption: stored (or already ours, which the
/// pool reports as `Landed` or `Unchanged` even over a rival) settles it
/// `sent`; a miss is attempted again; an inbox holding another value
/// fails it visibly ([`INBOX_TAKEN`]), as does a write the schema or
/// writer refuses ([`refuses`]); any other error is attempted again.
pub(crate) async fn attempt_inbox(
    host: &dyn FriendHost,
    record_key: &str,
    writer: &str,
    frame: &[u8],
) -> Attempt {
    use rekindle_records::port::SetOutcome;
    let Ok(Ok(records)) = host.node().map(|node| node.require_records()) else {
        tracing::debug!("inbox write deferred: the node or its record port is not up");
        return Attempt::Deferred;
    };
    let subkey = rekindle_types::dht_layout::request_inbox::REQUEST;
    match records
        .write_once(record_key, subkey, frame.to_vec(), Some(writer))
        .await
    {
        Ok(SetOutcome::Landed | SetOutcome::Unchanged) => Attempt::Sent,
        Ok(SetOutcome::Superseded(_)) => Attempt::Wedged(INBOX_TAKEN.to_owned()),
        Ok(outcome @ (SetOutcome::Offline | SetOutcome::Unconfirmed)) => {
            tracing::debug!(?outcome, "inbox write deferred");
            Attempt::Deferred
        }
        Err(e) if refuses(&e) => Attempt::Wedged(format!("inbox write refused: {e}")),
        Err(e) => {
            tracing::debug!(error = %e, "inbox write missed — attempted again");
            Attempt::Deferred
        }
    }
}

/// Whether an inbox write's error refuses it for good: the schema or the
/// writer (Veilid's "wrong writer" is an `InvalidArgument`
/// (`storage_manager/schema.rs` `check_subkey_value_data`), which the pool
/// reports as `Dht` because it is not transient (`dht/pool/mod.rs`
/// `transient`; the netsim's `SimDht` refuses the same way, plan E2.B S3),
/// or a value that can never be written. The network's misses, a closed pool
/// and the node not being ready are attempted again.
pub(crate) fn refuses(e: &rekindle_records::port::PortError) -> bool {
    use rekindle_records::port::PortError;
    matches!(
        e,
        PortError::Dht(_)
            | PortError::NotWritable(_)
            | PortError::SubkeyTooLarge { .. }
            | PortError::MessageTooLarge { .. }
            | PortError::KeyText(_)
            | PortError::Codec(_)
            | PortError::TooLargeToEncode(_)
            | PortError::Crypto(_)
    )
}
