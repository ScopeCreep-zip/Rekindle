//! AUDIT_GAP handler — the peer's chain of what this end sends waits on a
//! run of sequences, and states itself below them. The chains' owner,
//! which keeps their link inputs (`audit::replay::Sent`), compares the
//! statement with this end's outbound chain, then answers with the inputs
//! (AUDIT_REPLAY), or ends the session when it no longer keeps them
//! (`ChainInput::PeerGap`).

use tokio::sync::mpsc;

use crate::v4::codec::audit::gap as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::audit_merge::ChainInput;

/// # Errors
///
/// `Codec` for a payload that is no GAP.
pub fn handle(chains: &mpsc::Sender<ChainInput>, payload: &[u8]) -> Result<(), HandlerError> {
    let asked = codec::decode(payload)?;
    // A gap that cannot be queued is not answered now: the peer asks
    // again each stall interval while its gap stays open.
    if chains.try_send(ChainInput::PeerGap { stated: asked.stated(), gap: asked.gap }).is_err() {
        tracing::warn!(gap_start = asked.gap.start(), gap_end = asked.gap.end(), "gap not answered: the audit chains' queue is full");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::audit::chain::Statement;
    use crate::v4::audit::gap::Gap;

    #[test]
    fn a_gap_reaches_the_chains_with_its_range_and_what_it_states_below_it() {
        let asked = codec::AuditGapPayload { link: [7; 32], gap: Gap::new(3, 5).unwrap() };
        let mut payload = Vec::new();
        codec::encode(&asked, &mut payload);
        let (chains, mut taken) = mpsc::channel(1);
        handle(&chains, &payload).unwrap();
        let Ok(ChainInput::PeerGap { stated, gap }) = taken.try_recv() else {
            panic!("the gap was not queued for the chains");
        };
        assert_eq!((stated, gap), (Statement { next_seq: 3, link: [7; 32] }, asked.gap));
    }
}
