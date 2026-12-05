//! AUDIT_CHECKPOINT handler — hand the peer's checkpoint to audit_merge,
//! which owns the inbound chain and compares it there, at the position the
//! checkpoint names (`ChainInput::PeerCheckpoint`).

use tokio::sync::mpsc;

use crate::v4::codec::audit::checkpoint as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::audit_merge::ChainInput;

pub fn handle(chains: &mpsc::Sender<ChainInput>, payload: &[u8]) -> Result<(), HandlerError> {
    let checkpoint = codec::decode(payload)?;
    let (next_seq, link) = (checkpoint.next_seq, checkpoint.chain_link);
    // A checkpoint that cannot be queued is one comparison not made; the
    // peer's next covers the same chain.
    if chains.try_send(ChainInput::PeerCheckpoint { next_seq, link }).is_err() {
        tracing::warn!(next_seq, "checkpoint not compared: the audit chains' queue is full");
    }
    Ok(())
}
