use super::*;
use rekindle_types::epoch::Epoch;

fn at(epoch: u64, seq: u64) -> StreamPlace {
    StreamPlace {
        epoch: Epoch::restored(epoch),
        seq,
    }
}

fn edit(epoch: u64, seq: u64) -> ChangeKind {
    ChangeKind::Edit {
        place: at(epoch, seq),
    }
}

fn target(edit_place: Option<StreamPlace>, edit_count: u32, deleted: bool) -> ChangeTarget {
    ChangeTarget {
        sender_key: "AAbb".into(),
        edit_place,
        edit_count,
        deleted,
    }
}

#[test]
fn only_the_author_changes_its_message() {
    let t = target(None, 0, false);
    assert_eq!(
        judge_change(Some(&t), "ccdd", edit(1, 4)),
        Err(ChangeRefusal::NotAuthor)
    );
    assert_eq!(
        judge_change(Some(&t), "ccdd", ChangeKind::Delete),
        Err(ChangeRefusal::NotAuthor)
    );
    assert_eq!(judge_change(Some(&t), "aabb", edit(1, 4)), Ok(()));
    assert_eq!(
        judge_change(None, "aabb", ChangeKind::Delete),
        Err(ChangeRefusal::NoTarget)
    );
}

#[test]
fn the_latest_edit_by_place_wins_up_to_the_cap() {
    let shown = Some(at(1, 7));
    assert_eq!(
        judge_change(Some(&target(shown, 1, false)), "aabb", edit(1, 7)),
        Err(ChangeRefusal::Stale)
    );
    assert_eq!(
        judge_change(Some(&target(shown, MAX_EDITS, false)), "aabb", edit(1, 9)),
        Err(ChangeRefusal::EditLimit)
    );
}

/// An author whose stream began again numbers from 1: that edit is later than
/// a higher number of the epoch before, and not the other way round.
#[test]
fn an_edit_of_a_later_epoch_is_later_whatever_its_number() {
    assert_eq!(
        judge_change(
            Some(&target(Some(at(1, 500)), 1, false)),
            "aabb",
            edit(2, 1)
        ),
        Ok(())
    );
    assert_eq!(
        judge_change(
            Some(&target(Some(at(2, 1)), 1, false)),
            "aabb",
            edit(1, 501)
        ),
        Err(ChangeRefusal::Stale)
    );
}

#[test]
fn our_own_change_is_judged_without_a_place() {
    // Our edit's place is our stream's next: none refuses it.
    let last = Some(at(u64::MAX, u64::MAX));
    let shown = Some(at(1, 7));
    assert_eq!(
        judge_own_change(Some(&target(last, 1, false)), "aabb", true),
        Ok(())
    );
    assert_eq!(
        judge_own_change(Some(&target(shown, MAX_EDITS, false)), "aabb", true),
        Err(ChangeRefusal::EditLimit)
    );
    assert_eq!(
        judge_own_change(Some(&target(shown, MAX_EDITS, false)), "aabb", false),
        Ok(())
    );
    assert_eq!(
        judge_own_change(Some(&target(None, 0, true)), "aabb", false),
        Err(ChangeRefusal::Deleted)
    );
    assert_eq!(
        judge_own_change(Some(&target(None, 0, false)), "ccdd", true),
        Err(ChangeRefusal::NotAuthor)
    );
}

#[test]
fn a_tombstone_is_final() {
    let shown = Some(at(1, 7));
    let t = target(shown, MAX_EDITS, true);
    assert_eq!(
        judge_change(Some(&t), "aabb", edit(1, 99)),
        Err(ChangeRefusal::Deleted)
    );
    assert_eq!(
        judge_change(Some(&t), "aabb", ChangeKind::Delete),
        Err(ChangeRefusal::Deleted)
    );
    // A delete is allowed at any time before it, the cap reached or not.
    assert_eq!(
        judge_change(
            Some(&target(shown, MAX_EDITS, false)),
            "aabb",
            ChangeKind::Delete
        ),
        Ok(())
    );
}
