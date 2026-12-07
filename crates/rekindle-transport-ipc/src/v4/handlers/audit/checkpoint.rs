//! AUDIT_CHECKPOINT handler — hand what the peer states of its outbound
//! chain to audit_merge, which owns this end's chains and compares it
//! there with the inbound one, at the position stated
//! (`ChainInput::PeerStates`).

use tokio::sync::mpsc;

use crate::v4::audit::chain::Statement;
use crate::v4::codec::audit::checkpoint as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::audit_merge::{ChainInput, Direction};

/// # Errors
///
/// `Codec` for a payload that is no CHECKPOINT.
pub fn handle(chains: &mpsc::Sender<ChainInput>, payload: &[u8]) -> Result<(), HandlerError> {
    compare(chains, Direction::Inbound, codec::decode(payload)?);
    Ok(())
}

/// Queue what the peer states of the chain `of` for comparison with this
/// end's: the one way a statement reaches the chains, whatever frame
/// carried it. A statement that cannot be queued is one comparison not
/// made; the peer's next covers the same chain.
pub fn compare(chains: &mpsc::Sender<ChainInput>, of: Direction, statement: Statement) {
    if chains.try_send(ChainInput::PeerStates { of, statement }).is_err() {
        tracing::warn!(?of, next_seq = statement.next_seq, "statement not compared: the audit chains' queue is full");
    }
}
