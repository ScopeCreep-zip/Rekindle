use super::*;

#[test]
fn constant_changes_save_about_once_an_interval() {
    let start = Instant::now();
    let mut saver = Saver::default();
    let mut saves = 0;
    for step in 0..100 {
        let now = start + Duration::from_millis(100) * step;
        saver.changed(now);
        if saver.due().is_some_and(|due| due <= now) {
            saver.started(now);
            saver.finished(now, true);
            saves += 1;
        }
    }
    assert_eq!(saves, 10);
}

#[test]
fn a_change_during_a_save_is_saved_after_it() {
    let now = Instant::now();
    let mut saver = Saver::default();
    saver.changed(now);
    saver.started(now);
    assert_eq!(saver.due(), None);
    saver.changed(now);
    saver.finished(now, true);
    assert_eq!(saver.due(), Some(now + INTERVAL));
}

#[test]
fn a_failed_save_is_tried_again_after_a_growing_wait() {
    let now = Instant::now();
    let mut saver = Saver::default();
    saver.changed(now);
    for wait in [1, 2, 4, 8, 16, 32, 64, 64] {
        saver.started(now);
        saver.finished(now, false);
        assert_eq!(saver.due(), Some(now + INTERVAL * wait));
    }
    saver.started(now);
    saver.finished(now, true);
    assert_eq!(saver.due(), None);
}
