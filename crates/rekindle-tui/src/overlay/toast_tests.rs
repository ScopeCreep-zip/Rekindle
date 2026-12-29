use std::time::Duration;

use tokio::time::Instant;

use super::{Level, Toasts};

#[test]
fn news_goes_by_itself_and_an_error_waits_for_the_user() {
    let now = Instant::now();
    let mut toasts = Toasts::default();
    toasts.say(Level::Info, "alice joined", now);
    toasts.say(Level::Info, "alice joined", now);
    toasts.say(Level::Error, "not sent", now);
    assert_eq!(toasts.0.len(), 2, "the same news twice is one");
    let goes = toasts.expire(now).expect("the news goes");
    assert_eq!(toasts.expire(goes), None);
    assert_eq!(toasts.0.len(), 1);
    assert_eq!(toasts.expire(goes + Duration::from_secs(3600)), None);
    assert!(toasts.dismiss());
    assert!(!toasts.dismiss());
}
