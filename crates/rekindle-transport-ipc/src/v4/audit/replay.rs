//! What this end keeps of its outbound chain to answer a peer's AUDIT_GAP.
//!
//! A peer's AUDIT_GAP names sequences of ours it has not chained. Its
//! chain is repaired with what a chain is made of: the link inputs of the
//! packets sent under those sequences (`audit::chain::LinkInput`), which
//! the chains' owner keeps here as it chains them. No packet is kept or
//! sent again: the session's stream delivered every one, and what the peer
//! lacks is a link, not the bytes.
//!
//! The peer reports in every PING and PONG (`remote_next_seq`) the
//! sequence below which it has chained everything; no gap it names can lie
//! below it, so the inputs below it are let go ([`Sent::release_below`]).
//! No more are kept than one gap can name (`audit::gap::MAX_GAP_SEQS`); a
//! gap naming one let go is unfillable.
//!
//! A replay is taken on its sender's word, as every frame of the session
//! is: the frame carrying it is authenticated, and the inputs are not
//! verified one by one. What verifies them is the chain: a link input
//! other than the true one gives a link other than the one its sender
//! holds, and the next statement of the chain compared shows it
//! (`io::control_loop::audit_merge`), which the receiver of a replay asks
//! for at once.

use std::collections::VecDeque;

use super::chain::LinkInput;
use super::gap::{Gap, MAX_GAP_SEQS};

/// Sequences a gap names that are no longer kept: the peer's gap cannot
/// be filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unfillable {
    pub missing_seqs: Vec<u64>,
}

/// A count of inputs kept, as a distance in sequences.
fn count(inputs: usize) -> u64 {
    u64::try_from(inputs).expect("no more inputs are kept than MAX_GAP_SEQS")
}

/// The link inputs of the packets this end has chained outbound and the
/// peer may still name in a gap, in sequence order with none skipped.
#[derive(Debug, Default)]
pub struct Sent {
    /// The sequence of the oldest input kept; of the next to be chained
    /// when none is.
    first: u64,
    inputs: VecDeque<LinkInput>,
}

impl Sent {
    /// The packet `link` describes was chained, next in order.
    pub fn chained(&mut self, link: LinkInput) {
        if self.inputs.is_empty() {
            self.first = link.session_seq;
        }
        debug_assert_eq!(link.session_seq, self.first + count(self.inputs.len()), "a chain advances one sequence at a time");
        if self.inputs.len() == MAX_GAP_SEQS {
            self.inputs.pop_front();
            self.first += 1;
        }
        self.inputs.push_back(link);
    }

    /// Let go of every input below `next_seq`: the peer has chained them.
    pub fn release_below(&mut self, next_seq: u64) {
        let released = usize::try_from(next_seq.saturating_sub(self.first)).unwrap_or(usize::MAX).min(self.inputs.len());
        self.inputs.drain(..released);
        self.first += count(released);
    }

    /// How many inputs are kept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inputs.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
    }

    /// The input kept for `session_seq`.
    fn get(&self, session_seq: u64) -> Option<LinkInput> {
        let at = usize::try_from(session_seq.checked_sub(self.first)?).ok()?;
        self.inputs.get(at).copied()
    }

    /// The inputs of the sequences of `gap` that this end has chained, in
    /// order. A sequence it has yet to chain is left out: the peer asks
    /// again while its gap stays open.
    ///
    /// # Errors
    ///
    /// `Unfillable` naming every sequence let go.
    pub fn replay(&self, gap: Gap) -> Result<Vec<LinkInput>, Unfillable> {
        let mut links = Vec::new();
        let mut let_go = Vec::new();
        for seq in gap.seqs() {
            match self.get(seq) {
                Some(link) => links.push(link),
                None if seq < self.first => let_go.push(seq),
                None => {}
            }
        }
        if let_go.is_empty() { Ok(links) } else { Err(Unfillable { missing_seqs: let_go }) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(session_seq: u64) -> LinkInput {
        LinkInput { session_seq, key_epoch: 0, envelope_hash: [1; 32], header_hash: [0; 32], ciphertext_hash: [2; 32] }
    }

    fn sent(seqs: std::ops::Range<u64>) -> Sent {
        let mut sent = Sent::default();
        seqs.map(link).for_each(|link| sent.chained(link));
        sent
    }

    fn replayed(sent: &Sent, start: u64, end: u64) -> Result<Vec<u64>, Unfillable> {
        sent.replay(Gap::new(start, end).unwrap()).map(|links| links.iter().map(|link| link.session_seq).collect())
    }

    #[test]
    fn a_gap_is_answered_with_the_inputs_chained_under_its_sequences_in_order() {
        let sent = sent(0..10);
        assert_eq!(replayed(&sent, 3, 5), Ok(vec![3, 4, 5]));
        // Not yet chained here: left out, not refused.
        assert_eq!(replayed(&sent, 8, 11), Ok(vec![8, 9]));
    }

    #[test]
    fn a_gap_naming_an_input_let_go_is_unfillable() {
        let mut sent = sent(0..10);
        sent.release_below(4);
        assert_eq!(sent.len(), 6);
        assert_eq!(replayed(&sent, 3, 5), Err(Unfillable { missing_seqs: vec![3] }));
        assert_eq!(replayed(&sent, 4, 5), Ok(vec![4, 5]));
        // A report of progress already acted on, or beyond what is kept.
        sent.release_below(2);
        assert_eq!(sent.len(), 6);
        sent.release_below(99);
        assert!(sent.is_empty());
        sent.chained(link(10));
        assert_eq!(replayed(&sent, 10, 10), Ok(vec![10]));
    }

    #[test]
    fn no_more_is_kept_than_one_gap_can_name() {
        let kept = u64::try_from(MAX_GAP_SEQS).unwrap();
        let sent = sent(0..kept + 3);
        assert_eq!(sent.len(), MAX_GAP_SEQS);
        assert_eq!(replayed(&sent, 2, 3), Err(Unfillable { missing_seqs: vec![2] }));
        assert_eq!(replayed(&sent, 3, 4), Ok(vec![3, 4]));
    }
}
