//! `HeadHints` (plan E3.2 S7): read seqs, the frontier claim, the relay
//! rule and pruning.

use std::collections::BTreeSet;

use rekindle_governance_runtime::anti_entropy::FrontierRead;
use rekindle_types::dht_layout::member_record::FRONTIER;

use super::HeadHints;

/// One member's `u64::MAX` hint must not mute a record (register S7l,
/// `evidence/slot-integrity.md` §4.3): the seq kept is the one read
/// from the DHT, so the record's next real advance is still read.
#[test]
fn a_hint_at_u64_max_does_not_mute_the_record() {
    let mut hints = HeadHints::default();
    assert!(hints.worth_reading("M", 2, u64::MAX));
    assert!(hints.record_read("M", 2, 7), "the DHT held seq 7");
    assert!(
        hints.worth_reading("M", 2, 8),
        "the record's real seq 8 is still read"
    );
    assert!(!hints.worth_reading("M", 2, 7), "seq 7 was read");
    assert!(hints.record_read("M", 2, 8));
    assert!(
        !hints.record_read("M", 2, 8),
        "an unmoved read is not acted on"
    );
}

/// A subkey's first value is at seq 0 (Veilid `ValueSeqNum::next`
/// from NONE): a hint at seq 0 for a subkey never read is worth a
/// read, and that read is acted on, so a re-joiner's first post on
/// its fresh member record reaches the members by its own hint
/// (netsim `a_rejoin_missed_by_gossip_converges_by_the_sweep`).
#[test]
fn a_first_value_at_seq_0_is_read() {
    let mut hints = HeadHints::default();
    assert!(hints.worth_reading("M", 4, 0), "subkey 4 was never read");
    assert!(hints.record_read("M", 4, 0), "the first read is acted on");
    assert!(!hints.worth_reading("M", 4, 0), "seq 0 was read");
    assert!(!hints.record_read("M", 4, 0));
    assert!(hints.worth_reading("M", 4, 1));
}

/// A ring change and a hint for one frontier write, interleaved as two
/// concurrent triggers do (the second arrives while the first's DHT reads
/// run): one catch-up, and none again for the seq it read (review S7m
/// 83f7fc6b P1; with check-then-act both would read).
#[test]
fn concurrent_triggers_for_one_write_cost_one_catch_up() {
    let mut hints = HeadHints::default();
    assert!(
        hints.claim_frontier("M", Some(5), true),
        "the ring change claims"
    );
    assert!(
        !hints.claim_frontier("M", Some(5), false),
        "the hint is refused"
    );
    assert!(
        !hints.claim_frontier("M", Some(5), true),
        "so is a second ring change"
    );
    assert_eq!(
        hints.finish_frontier("M", Some(5), false),
        None,
        "nothing to read again"
    );
    assert!(!hints.claim_frontier("M", Some(5), false), "seq 5 was read");
    assert!(hints.claim_frontier("M", Some(6), false), "seq 6 was not");
}

/// A frontier written after the claimed catch-up read is caught up once
/// more, and a catch-up that ended incomplete is retried for a refused
/// trigger; a lying `u64::MAX` hint costs one extra read, then nothing.
#[test]
fn a_write_refused_mid_flight_is_read_again_once() {
    let mut hints = HeadHints::default();
    assert!(hints.claim_frontier("M", Some(5), false));
    assert!(!hints.claim_frontier("M", Some(6), false));
    assert_eq!(
        hints.finish_frontier("M", Some(5), false),
        Some(FrontierRead::Hinted { minimum: Some(6) })
    );
    assert_eq!(hints.finish_frontier("M", Some(6), true), None);

    assert!(hints.claim_frontier("M", Some(7), false));
    assert!(!hints.claim_frontier("M", Some(7), true));
    assert_eq!(
        hints.finish_frontier("M", None, false),
        Some(FrontierRead::Refetch { minimum: 7 }),
        "incomplete: read again"
    );
    assert!(hints.record_read("M", FRONTIER, 7));
    assert!(!hints.claim_frontier("M", Some(u64::MAX), false));
    assert_eq!(
        hints.finish_frontier("M", Some(7), true),
        Some(FrontierRead::Hinted {
            minimum: Some(u64::MAX)
        })
    );
    assert_eq!(
        hints.finish_frontier("M", Some(7), false),
        Some(FrontierRead::Refetch { minimum: u64::MAX })
    );
    assert_eq!(
        hints.finish_frontier("M", Some(7), true),
        None,
        "a completed capped attempt releases the claim"
    );
    assert!(
        hints.worth_reading("M", FRONTIER, 8),
        "seq 7 is what was read"
    );
}

/// The coverage rule (review of #121): a ring frontier read is relayed
/// when it names a commit of the record's member past the last one
/// relayed, and a republish naming the same commit is not (review S7m
/// 83f7fc6b P2).
#[test]
fn a_frontier_naming_a_new_commit_relays_and_a_republish_does_not() {
    let mut hints = HeadHints::default();
    assert!(hints.relays_commit("M", Some(4)), "the append's frontier");
    assert!(
        !hints.relays_commit("M", Some(4)),
        "a republish after a rebuild names the same commit"
    );
    assert!(hints.relays_commit("M", Some(5)), "the next append");
}

/// Review of #121 P1: the frontier's seq can be several writes past the
/// one seen with the head change (republishes in between, a watch that
/// came late). What the frontier covers decides, not how far its seq
/// moved: a new commit relays across any gap.
#[test]
fn a_new_commit_relays_across_a_gap_in_frontier_seqs() {
    let mut hints = HeadHints::default();
    assert!(hints.relays_commit("M", Some(1)));
    assert!(
        hints.relays_commit("M", Some(2)),
        "the append's frontier, many frontier writes after the last relay"
    );
}

/// Review of #121 P2: a head change whose frontier this watcher never
/// saw leaves nothing that relays the member's next routine republish.
/// The republish names the commit the head change made, already relayed
/// by whoever read it first here, or names an older one.
#[test]
fn a_routine_republish_long_after_a_head_change_is_not_relayed() {
    let mut hints = HeadHints::default();
    assert!(hints.relays_commit("M", Some(7)));
    for _ in 0..4 {
        assert!(!hints.relays_commit("M", Some(7)), "a routine republish");
    }
    assert!(
        !hints.relays_commit("M", Some(6)),
        "a delayed read of an older frontier"
    );
}

/// Frontier first: the frontier write can be read before the op-log head
/// change is reported (two subkeys, two notifications in either order).
/// The frontier read alone decides; the head change that follows names no
/// frontier and relays nothing more.
#[test]
fn a_frontier_read_before_its_head_change_relays_once() {
    let mut hints = HeadHints::default();
    assert!(
        hints.relays_commit("M", Some(3)),
        "read before the head change"
    );
    assert!(
        !hints.relays_commit("M", Some(3)),
        "the same frontier read again with the head change"
    );
}

/// Delayed and coalesced changes (LF7c, netsim `ring_frontier`): Veilid
/// reports a change from each node holding our watch, so one read can
/// cover several commits and an older report can arrive after. The newest
/// commit relays once; a late report of an earlier one relays nothing.
#[test]
fn coalesced_and_delayed_reports_relay_the_newest_commit_once() {
    let mut hints = HeadHints::default();
    assert!(
        hints.relays_commit("M", Some(12)),
        "one read covering commits 10 to 12"
    );
    assert!(
        !hints.relays_commit("M", Some(11)),
        "a delayed report of 11"
    );
    assert!(!hints.relays_commit("M", Some(12)), "12 reported again");
}

/// An unknown commit (no frontier read in this flight, a frontier that
/// did not decode, or one naming none of the member's ops) relays nothing
/// and records nothing: the member's next commit still relays.
#[test]
fn an_unknown_commit_relays_nothing_and_records_nothing() {
    let mut hints = HeadHints::default();
    assert!(!hints.relays_commit("M", None));
    assert!(
        hints.relays_commit("M", Some(0)),
        "the first commit is seq 0"
    );
    assert!(!hints.relays_commit("M", None));
    assert!(hints.relays_commit("M", Some(1)));
}

/// A departed member's record is forgotten after a rebuild; a current
/// member's read seqs and relayed commit are kept.
#[test]
fn a_departed_members_entries_are_pruned() {
    let mut hints = HeadHints::default();
    hints.record_read("Gone", FRONTIER, 4);
    hints.record_read("Kept", FRONTIER, 4);
    hints.relays_commit("Gone", Some(1));
    hints.relays_commit("Kept", Some(1));
    hints.retain_records(&BTreeSet::from(["Kept".to_owned()]));
    assert!(
        hints.worth_reading("Gone", FRONTIER, 4),
        "Gone's seq was dropped"
    );
    assert!(
        hints.relays_commit("Gone", Some(1)),
        "and its relayed commit"
    );
    assert!(!hints.worth_reading("Kept", FRONTIER, 4));
    assert!(!hints.relays_commit("Kept", Some(1)));
}

/// Review S7m part 2 P2: a frontier the ring or a hint read is the read
/// the community's sweeps see (one `SeenFrontiers`), and the reverse.
#[test]
fn the_ring_and_the_sweeps_share_one_frontier_read_set() {
    let mut hints = HeadHints::default();
    let sweep = hints.frontiers();
    assert!(hints.claim_frontier("VLD0:m", Some(5), true));
    assert_eq!(hints.finish_frontier("VLD0:m", Some(5), false), None);
    assert!(
        !sweep.unread("VLD0:m", 5),
        "the sweep skips what the ring read"
    );
    sweep.mark_read("VLD0:m", 7);
    assert!(
        !hints.worth_reading("VLD0:m", FRONTIER, 7),
        "the ring skips what the sweep read"
    );
}

#[test]
fn a_joined_claim_keeps_older_values_out_of_the_shared_read_marker() {
    let mut hints = HeadHints::default();
    let sweep = hints.frontiers();
    assert!(hints.claim_frontier("M", Some(4), true));
    assert!(!hints.claim_frontier("M", Some(5), true));
    assert!(!sweep.mark_read("M", 4));
    assert_eq!(
        hints.finish_frontier("M", Some(4), false),
        Some(FrontierRead::Hinted { minimum: Some(5) })
    );
    assert_eq!(sweep.get("M"), None);
    assert_eq!(hints.finish_frontier("M", Some(5), false), None);
    assert_eq!(sweep.get("M"), Some(5));
}
