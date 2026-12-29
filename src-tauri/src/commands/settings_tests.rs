use super::*;
use rekindle_node::host::panic_shortcut::{PanicRoute, UNAVAILABLE};
use std::sync::Arc;

/// The answer, and the chord the Host was asked to arm with: `None` when it
/// was never asked.
async fn arm_with(
    shortcut: Option<&str>,
    route: PanicRoute,
) -> (Result<Done<()>, CommandError>, Option<Option<String>>) {
    let asked = Arc::new(parking_lot::Mutex::new(None));
    let seen = Arc::clone(&asked);
    let answer = arm_checked(shortcut.map(str::to_owned), async { route }, |shortcut| {
        *seen.lock() = Some(shortcut);
        async move {
            Ok(Done {
                value: (),
                undo: None,
            })
        }
    })
    .await;
    let asked = asked.lock().take();
    (answer, asked)
}

/// A chord this desktop cannot deliver (COSMIC without the portal) is
/// refused with the Host's reason verbatim and says nothing was armed;
/// the arming never reaches the Host, so the duress passphrase is not
/// half-armed.
#[tokio::test]
async fn an_undeliverable_chord_arms_nothing_and_says_why() {
    let (answer, asked) = arm_with(
        Some("CommandOrControl+Shift+F12"),
        PanicRoute::Unavailable(UNAVAILABLE),
    )
    .await;
    assert!(asked.is_none(), "the Host was asked to arm");
    assert_eq!(
        answer.expect_err("refused"),
        CommandError::Failed {
            code: 400,
            message: UNAVAILABLE.to_owned(),
            remediation: Some(NOTHING_ARMED.to_owned()),
        }
    );
}

/// A chord that is not one is refused the same way, and arms nothing.
#[tokio::test]
async fn an_unparsable_chord_arms_nothing() {
    let (answer, asked) = arm_with(Some("not a chord"), PanicRoute::OsGrab).await;
    assert!(asked.is_none());
    assert!(matches!(
        answer,
        Err(CommandError::Failed { remediation: Some(r), .. }) if r == NOTHING_ARMED
    ));
}

/// The duress passphrase alone is armed whatever the desktop offers
/// (the explicit "without a shortcut" action), and a deliverable chord
/// goes to the Host with it.
#[tokio::test]
async fn without_a_chord_or_with_a_deliverable_one_the_host_arms() {
    let (answer, asked) = arm_with(None, PanicRoute::Unavailable(UNAVAILABLE)).await;
    assert!(answer.is_ok());
    assert_eq!(asked, Some(None));
    let (answer, asked) = arm_with(Some("CommandOrControl+Shift+F12"), PanicRoute::Portal).await;
    assert!(answer.is_ok());
    assert_eq!(asked, Some(Some("CommandOrControl+Shift+F12".to_owned())));
}
