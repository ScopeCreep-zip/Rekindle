//! A failed awaited leave send logs a fixed line: the error's text, which
//! names the community and the channel, never reaches the log.

use rekindle_utils::log_capture::CapturedLines;

use super::handed_off;

const COMMUNITY: &str = "community-fixture-7f3a";
const CHANNEL: &str = "channel-fixture-91c2";

/// What `handed_off` answers for `sent`, and the lines it logged.
fn logged(sent: Result<usize, String>) -> (usize, String) {
    let kept = CapturedLines::default();
    let writer = kept.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let answered = tracing::subscriber::with_default(subscriber, || {
        handed_off(sent, "voice adapter: direct channel send failed")
    });
    (answered, kept.text())
}

#[test]
fn a_failed_send_logs_no_identifier_and_reaches_no_peer() {
    let (answered, line) = logged(Err(format!(
        "active voice session is not bound to {COMMUNITY}/{CHANNEL}"
    )));
    assert_eq!(answered, 0);
    assert!(
        line.contains("voice adapter: direct channel send failed"),
        "{line}"
    );
    assert!(!line.contains(COMMUNITY), "{line}");
    assert!(!line.contains(CHANNEL), "{line}");
}

#[test]
fn a_send_answers_its_hand_off_count_unlogged() {
    let (answered, line) = logged(Ok(3));
    assert_eq!(answered, 3);
    assert_eq!(line, "");
}
