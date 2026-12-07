//! AUDIT_QUERY handler — the peer asks for a statement of this end's
//! outbound chain now: the chains' owner answers with an AUDIT_CHECKPOINT
//! (`ChainInput::CheckpointAsked`), which the peer compares as it does
//! every checkpoint. An AUDIT_QUERY carries nothing.

use tokio::sync::mpsc;

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::audit_merge::ChainInput;

/// # Errors
///
/// `Codec` for a QUERY that carries anything.
pub fn handle(chains: &mpsc::Sender<ChainInput>, payload: &[u8]) -> Result<(), HandlerError> {
    decode_exact(payload, |_| Ok::<(), CodecError>(()))?;
    // One that cannot be queued is a checkpoint not sent now; the next
    // the cadence makes due states the same chain.
    if chains.try_send(ChainInput::CheckpointAsked).is_err() {
        tracing::warn!("checkpoint not sent on request: the audit chains' queue is full");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_asks_the_chains_for_a_checkpoint_and_one_carrying_anything_is_refused() {
        let (chains, mut asked) = mpsc::channel(1);
        handle(&chains, &[]).unwrap();
        assert!(matches!(asked.try_recv(), Ok(ChainInput::CheckpointAsked)));
        assert!(matches!(handle(&chains, &[0]), Err(HandlerError::Codec(CodecError::Trailing { remaining: 1 }))));
        assert!(asked.try_recv().is_err());
    }
}
