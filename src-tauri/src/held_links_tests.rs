//! The link a committed review carries is read by what was asked, only for
//! a review this shell is waiting on, and follows a review asked again.

use rekindle_types::dto::skin_run::{ShellOp, SkinPressed, SkinRun};
use rekindle_types::intent::IntentId;
use serde_json::json;

use super::{Asked, HeldLinks};

const URL: &str = "https://example.org/";

fn id(n: u64) -> IntentId {
    IntentId::v7(n, [0; 10])
}

fn pressed(request: &str) -> serde_json::Value {
    serde_json::to_value(SkinPressed::Requested {
        request: request.to_owned(),
        value: json!(URL),
    })
    .unwrap()
}

#[test]
fn a_link_asked_for_is_its_reviews_answer() {
    let held = HeldLinks::default();
    held.held(id(1), Asked::Link);
    assert_eq!(held.committed(id(1), &json!(URL)).as_deref(), Some(URL));
    assert_eq!(held.committed(id(1), &json!(URL)), None, "answered once");
}

#[test]
fn a_review_nobody_here_asked_for_opens_nothing() {
    let held = HeldLinks::default();
    assert_eq!(held.committed(id(1), &json!(URL)), None);
    assert_eq!(held.committed(id(1), &pressed("LinkOpen")), None);
}

#[test]
fn a_pressed_link_is_opened_and_another_pressed_feature_is_not() {
    let held = HeldLinks::default();
    held.held(id(1), Asked::Press);
    held.held(id(2), Asked::Press);
    held.held(id(3), Asked::Press);
    assert_eq!(
        held.committed(id(1), &pressed("LinkOpen")).as_deref(),
        Some(URL)
    );
    // A game launch answers a string too; it is no link.
    assert_eq!(held.committed(id(2), &pressed("GameLaunch")), None);
    let run = serde_json::to_value(SkinPressed::Run(SkinRun::Shell(ShellOp::Minimize))).unwrap();
    assert_eq!(held.committed(id(3), &run), None);
}

#[test]
fn a_review_asked_again_is_followed_to_its_new_id() {
    let held = HeldLinks::default();
    held.held(id(1), Asked::Press);
    held.held_again(id(1), id(2));
    assert_eq!(held.committed(id(1), &pressed("LinkOpen")), None);
    assert_eq!(
        held.committed(id(2), &pressed("LinkOpen")).as_deref(),
        Some(URL)
    );
}

#[test]
fn a_dropped_review_and_a_cleared_identity_leave_nothing() {
    let held = HeldLinks::default();
    held.held(id(1), Asked::Link);
    held.held(id(2), Asked::Link);
    held.dropped(id(1));
    assert_eq!(held.committed(id(1), &json!(URL)), None);
    held.clear();
    assert_eq!(held.committed(id(2), &json!(URL)), None);
}
