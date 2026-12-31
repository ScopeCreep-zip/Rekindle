use std::collections::BTreeSet;

use super::*;

fn runs(set: &SeqSet) -> Vec<(u64, u64)> {
    set.runs().collect()
}

#[test]
fn what_was_missed_is_the_space_between_two_runs() {
    let mut set = SeqSet::default();
    for seq in [1, 2, 3, 6, 7] {
        assert_eq!(set.insert(seq, seq), Ok(true));
    }
    assert_eq!(runs(&set), [(1, 3), (6, 7)]);
    assert!(!set.contains(4) && !set.contains(8));
    assert_eq!(set.insert(4, 5), Ok(true));
    assert_eq!(runs(&set), [(1, 7)], "filled, so one run again");
    assert_eq!(set.insert(2, 6), Ok(false));
}

#[test]
fn taking_one_out_splits_its_run() {
    let mut set = SeqSet::try_from(vec![(1, 5)]).unwrap();
    assert!(set.remove(3));
    assert_eq!(runs(&set), [(1, 2), (4, 5)]);
    assert!(set.remove(1) && set.remove(5));
    assert_eq!(runs(&set), [(2, 2), (4, 4)]);
    assert!(!set.remove(3));
}

#[test]
fn what_is_not_a_run_is_refused() {
    assert!(SeqSet::try_from(vec![(0, 4)]).is_err(), "counted from 1");
    assert!(SeqSet::try_from(vec![(1, 2), (9, 8)]).is_err());
    assert!(serde_json::from_str::<SeqSet>("[[3,1]]").is_err());
    let set = SeqSet::try_from(vec![(1, 2), (9, u64::MAX)]).unwrap();
    let text = serde_json::to_string(&set).unwrap();
    assert_eq!(serde_json::from_str::<SeqSet>(&text).unwrap(), set);
}

/// Every operation against a plain set of numbers, for every pair of runs in
/// a small range, each put in on top of every other.
#[test]
fn it_agrees_with_a_plain_set() {
    const TOP: u64 = 7;
    let all = || (1..=TOP).flat_map(|first| (first..=TOP).map(move |last| (first, last)));
    for a in all() {
        for b in all() {
            for gone in 1..=TOP {
                let mut set = SeqSet::default();
                let mut plain = BTreeSet::new();
                for (first, last) in [a, b] {
                    let grew = set.insert(first, last).unwrap();
                    let before = plain.len();
                    plain.extend(first..=last);
                    assert_eq!(grew, plain.len() > before, "{a:?} then {b:?}");
                }
                assert_eq!(set.remove(gone), plain.remove(&gone));
                let held: BTreeSet<u64> = (1..=TOP).filter(|n| set.contains(*n)).collect();
                assert_eq!(held, plain, "{a:?} and {b:?} without {gone}");
                let ends: Vec<_> = set.runs().collect();
                assert!(
                    ends.windows(2).all(|w| w[0].1 + 1 < w[1].0),
                    "runs neither overlap nor touch: {ends:?}"
                );
            }
        }
    }
}
