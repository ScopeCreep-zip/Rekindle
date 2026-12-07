//! AUDIT_REPLAY handler — give the link inputs the peer replays, in
//! answer to our AUDIT_GAP, to the chains' owner, which places the ones
//! the inbound chain is missing (`ChainInput::Replayed`) and has the peer
//! state its chain at once, so that a replay that is not what the peer
//! chained is found by the comparison (`audit::replay`).
//!
//! If the links cannot reach the chains, the inbound chain's gap stays
//! open until it is asked for again, which it is each stall interval.

use tokio::sync::mpsc;

use crate::v4::codec::audit::replay as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::audit_merge::ChainInput;

/// # Errors
///
/// `Codec` for a payload that is no REPLAY.
pub fn handle(chains: &mpsc::Sender<ChainInput>, payload: &[u8]) -> Result<(), HandlerError> {
    let replay = codec::decode(payload)?;
    let links: Vec<_> = replay.links().collect();
    if links.is_empty() {
        return Ok(());
    }
    if chains.try_send(ChainInput::Replayed(links)).is_err() {
        tracing::warn!("replay not taken: the audit chains' queue is full");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::audit::chain::LinkInput;

    #[test]
    fn a_replays_links_reach_the_chains_and_an_empty_one_reaches_nothing() {
        let link = LinkInput { session_seq: 4, key_epoch: 0, envelope_hash: [1; 32], header_hash: [0; 32], ciphertext_hash: [2; 32] };
        let (chains, mut taken) = mpsc::channel(1);
        let replay = |links: &[LinkInput]| {
            let mut payload = Vec::new();
            codec::encode(links, &mut payload).unwrap();
            payload
        };
        handle(&chains, &replay(&[])).unwrap();
        assert!(taken.try_recv().is_err());
        handle(&chains, &replay(&[link])).unwrap();
        assert!(matches!(taken.try_recv(), Ok(ChainInput::Replayed(links)) if links == [link]));
    }
}
