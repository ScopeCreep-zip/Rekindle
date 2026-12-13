use super::CallMutes;

#[test]
fn a_mute_runs_until_its_end_and_not_after() {
    let mutes = CallMutes::default();
    mutes.mute("peer".to_owned(), 1_000, 500);
    assert!(mutes.is_muted("peer", 1_000));
    assert!(mutes.is_muted("peer", 1_499));
    assert!(!mutes.is_muted("peer", 1_500));
    assert!(!mutes.is_muted("other", 1_000));
}

#[test]
fn a_new_mute_drops_the_ended_ones_and_clear_forgets_all() {
    let mutes = CallMutes::default();
    mutes.mute("old".to_owned(), 0, 10);
    mutes.mute("new".to_owned(), 100, 1_000);
    assert_eq!(mutes.until.lock().len(), 1);
    mutes.clear();
    assert!(!mutes.is_muted("new", 200));
}
