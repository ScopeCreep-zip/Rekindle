//! `SkinApplyFailed` through `HostApi::call` (plan SK2-T1): a window
//! reports a skin it could not apply; the request is validated, the Host
//! logs it at WARN, tells that window and Settings
//! (`SystemEvent::SkinApplyFailed`) and ends a trial of that skin at once.

use std::time::Duration;

use rekindle_ipc::protocol::{IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_skin::{builtin, validate};
use rekindle_types::dto::skin_library::{SkinApplyFailure, SkinEntry, SkinLibrary};
use rekindle_types::subscription_events::{StreamFrame, SubscriptionEvent, SystemEvent};

use super::skin_requests::{data, run, stand_in};
use super::skin_trial::shown;
use super::{create_ann, offline_host, status_of};
use crate::host::direct_call_tests::{capture, Captured};
use crate::host::Host;

// No 16-hex run, which the log scrubber would cut.
const REPORTING_WINDOW: &str = "chat-ann";

fn image() -> SkinApplyFailure {
    SkinApplyFailure::ImageDecode {
        path: "skin://pkg/frame/top.png".into(),
    }
}

fn failed(window: &str, skin: &str, cause: SkinApplyFailure) -> IpcRequest {
    IpcRequest::SkinApplyFailed {
        window: window.into(),
        skin: Some(skin.into()),
        cause,
    }
}

async fn report(host: &Host, request: IpcRequest) -> IpcResponse {
    host.call(Caller::shell(), request).await
}

async fn library(host: &Host) -> SkinLibrary {
    data(host.call(Caller::shell(), IpcRequest::SkinList).await)
}

/// The next `SkinApplyFailed` on the journal, as (window, skin, cause, reverted, notify_settings).
async fn next_failed(
    events: &mut rekindle_events::EventStream,
) -> (String, String, SkinApplyFailure, bool, bool) {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), events.next())
            .await
            .expect("SkinApplyFailed within 10 s")
            .expect("an event");
        if let StreamFrame::Event(s) = frame {
            if let SubscriptionEvent::System(SystemEvent::SkinApplyFailed {
                window,
                skin,
                cause,
                notice,
                reverted,
                notify_settings,
            }) = s.event
            {
                assert_eq!(
                    notice,
                    cause.notice(),
                    "the event carries the Host's words for its cause"
                );
                return (window, skin, cause, reverted, notify_settings);
            }
        }
    }
}

#[tokio::test]
async fn a_report_out_of_bounds_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let long = "x".repeat(65);
    for request in [
        failed("", builtin::DEFAULT, image()),
        failed(&long, builtin::DEFAULT, image()),
        failed(REPORTING_WINDOW, "", image()),
        failed(REPORTING_WINDOW, &"p".repeat(129), image()),
        failed(
            REPORTING_WINDOW,
            builtin::DEFAULT,
            SkinApplyFailure::ImageDecode {
                path: String::new(),
            },
        ),
        failed(
            REPORTING_WINDOW,
            builtin::DEFAULT,
            SkinApplyFailure::SheetError {
                detail: "d".repeat(1025),
            },
        ),
        failed(
            REPORTING_WINDOW,
            builtin::DEFAULT,
            SkinApplyFailure::WindowTooSmall {
                width: 0,
                height: 380,
            },
        ),
    ] {
        assert_eq!(
            status_of(&report(&host, request.clone()).await),
            Some(400),
            "{request:?}"
        );
    }
}

/// Before unlock (the login window's device skin) and with no trial, the
/// report is logged and told, and nothing is reverted.
#[tokio::test]
async fn a_report_without_a_trial_is_told_and_reverts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let mut events = host.ctx.journal.subscribe(None);
    let sheet = SkinApplyFailure::SheetError {
        detail: "the stylesheet failed to load".into(),
    };
    let locked = report(&host, failed("login", builtin::DEFAULT, sheet.clone())).await;
    assert_eq!(
        status_of(&locked),
        None,
        "answered before unlock: {locked:?}"
    );
    assert_eq!(
        next_failed(&mut events).await,
        ("login".into(), builtin::DEFAULT.into(), sheet, false, true)
    );

    create_ann(&host).await;
    let before = library(&host).await.active;
    let mut events = host.ctx.journal.subscribe(None);
    let unlocked = report(&host, failed(REPORTING_WINDOW, builtin::DEFAULT, image())).await;
    assert_eq!(status_of(&unlocked), None, "{unlocked:?}");
    assert_eq!(
        next_failed(&mut events).await,
        (
            REPORTING_WINDOW.into(),
            builtin::DEFAULT.into(),
            image(),
            false,
            true,
        )
    );
    assert_eq!(library(&host).await.active, before);
}

/// A library skin on trial that a window could not apply is reverted at
/// once, the stored choice back in every window, and the failure is
/// logged at WARN.
#[tokio::test]
async fn a_skin_on_trial_that_fails_is_reverted_and_logged() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let canonical = validate::run(builtin::PACKS[0].bytes).unwrap();
    host.ctx
        .skin
        .helper
        .set(stand_in(&dir, &Ok(canonical.clone())))
        .unwrap();
    let (answer, _) = run(
        &host,
        IpcRequest::SkinImport {
            bytes: canonical.bytes,
        },
    )
    .await;
    let id = data::<SkinEntry>(answer).id;
    let before = library(&host).await.active;
    let chosen: SkinLibrary = data(
        run(&host, IpcRequest::SkinSelect { id: id.clone() })
            .await
            .0,
    );
    assert!(chosen.trial.is_some(), "a library skin goes on trial");
    assert_eq!(shown(&host).await, id);

    let mut size_events = host.ctx.journal.subscribe(None);
    let constrained = SkinApplyFailure::WindowTooSmall {
        width: 470,
        height: 380,
    };
    let size_report = report(&host, failed(REPORTING_WINDOW, &id, constrained.clone())).await;
    assert_eq!(status_of(&size_report), None, "{size_report:?}");
    assert_eq!(
        next_failed(&mut size_events).await,
        (
            REPORTING_WINDOW.into(),
            id.clone(),
            constrained,
            false,
            false
        )
    );
    assert!(library(&host).await.trial.is_some());
    assert_eq!(shown(&host).await, id);

    let mut events = host.ctx.journal.subscribe(None);
    let captured = Captured::default();
    let answer = {
        let _armed = capture(&captured);
        report(&host, failed(REPORTING_WINDOW, &id, image())).await
    };
    assert_eq!(status_of(&answer), None, "{answer:?}");
    assert_eq!(
        next_failed(&mut events).await,
        (REPORTING_WINDOW.into(), id.clone(), image(), true, true)
    );
    let after = library(&host).await;
    assert!(after.trial.is_none(), "the trial ended");
    assert_eq!(after.active, before);
    assert_eq!(shown(&host).await, before, "the stored choice is back");
    let log = String::from_utf8(captured.0.lock().clone()).unwrap();
    let line = log
        .lines()
        .find(|l| l.contains("a window could not apply a skin"))
        .unwrap_or_else(|| panic!("no WARN line in {log}"));
    assert!(line.contains("WARN"), "{line}");
    assert!(line.contains(REPORTING_WINDOW), "{line}");
}

const REPORTING_WINDOWS: [&str; 3] = ["chat-ann", "buddy-list", "settings"];

fn sheet() -> SkinApplyFailure {
    SkinApplyFailure::SheetError {
        detail: "the stylesheet failed to load".into(),
    }
}

/// Each window is told once. A different cause or a re-apply starts a
/// fresh failure, including its Settings notice and WARN.
#[tokio::test]
async fn n_windows_reporting_one_failure_publish_one_event_per_window() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let canonical = validate::run(builtin::PACKS[0].bytes).unwrap();
    host.ctx
        .skin
        .helper
        .set(stand_in(&dir, &Ok(canonical)))
        .unwrap();
    let mut events = host.ctx.journal.subscribe(None);
    for round in 0..2 {
        if round == 1 {
            let again: SkinLibrary = data(
                run(
                    &host,
                    IpcRequest::SkinSelect {
                        id: builtin::DEFAULT.into(),
                    },
                )
                .await
                .0,
            );
            assert_eq!(again.active, builtin::DEFAULT);
        }

        let captured = Captured::default();
        {
            let _armed = capture(&captured);
            for window in REPORTING_WINDOWS {
                for _ in 0..2 {
                    let answer = report(&host, failed(window, builtin::DEFAULT, image())).await;
                    assert_eq!(data::<String>(answer), image().notice());
                }
            }
        }
        assert_warned_once(&captured);
        let _ = report(
            &host,
            failed(REPORTING_WINDOWS[1], builtin::DEFAULT, sheet()),
        )
        .await;

        for (index, window) in REPORTING_WINDOWS.into_iter().enumerate() {
            assert_eq!(
                next_failed(&mut events).await,
                (
                    window.into(),
                    builtin::DEFAULT.into(),
                    image(),
                    false,
                    index == 0
                ),
                "round {round}"
            );
        }
        assert_eq!(
            next_failed(&mut events).await,
            (
                REPORTING_WINDOWS[1].into(),
                builtin::DEFAULT.into(),
                sheet(),
                false,
                true
            ),
            "round {round}: the next event is for the other cause"
        );
    }
}

fn assert_warned_once(captured: &Captured) {
    let log = String::from_utf8(captured.0.lock().clone()).unwrap();
    let warned = log
        .lines()
        .filter(|l| l.contains("WARN") && l.contains("a window could not apply a skin"))
        .count();
    assert_eq!(warned, 1, "{log}");
}

#[tokio::test]
async fn two_windows_that_never_started_apply_each_get_the_load_timeout_notice() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let cursor = host.ctx.journal.head();
    let cause = SkinApplyFailure::load_timeout();
    let captured = Captured::default();
    {
        let _armed = capture(&captured);
        for window in ["buddy-list", REPORTING_WINDOW] {
            let answer = report(&host, failed(window, builtin::DEFAULT, cause.clone())).await;
            assert_eq!(
                data::<String>(answer),
                SkinApplyFailure::LOAD_TIMEOUT_MESSAGE
            );
        }
    }
    assert_warned_once(&captured);

    let notices: Vec<_> = host
        .ctx
        .journal
        .replay(cursor)
        .into_iter()
        .filter_map(|frame| {
            let StreamFrame::Event(event) = frame else {
                return None;
            };
            let SubscriptionEvent::System(SystemEvent::SkinApplyFailed {
                window,
                skin,
                cause: reported,
                notice,
                reverted,
                notify_settings,
            }) = event.event
            else {
                return None;
            };
            assert_eq!(skin, builtin::DEFAULT);
            assert_eq!(reported, cause);
            assert!(!reverted);
            Some((window, notice, notify_settings))
        })
        .collect();
    let notice = SkinApplyFailure::LOAD_TIMEOUT_MESSAGE.to_owned();
    assert_eq!(
        notices,
        [
            ("buddy-list".into(), notice.clone(), true),
            (REPORTING_WINDOW.into(), notice, false),
        ]
    );
}

/// A failed trial is reverted once and Settings is told once. All
/// reporting windows learn the outcome, including after a retrial.
#[tokio::test]
async fn n_windows_failing_a_trial_revert_it_once_and_tell_each_window() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let canonical = validate::run(builtin::PACKS[0].bytes).unwrap();
    host.ctx
        .skin
        .helper
        .set(stand_in(&dir, &Ok(canonical.clone())))
        .unwrap();
    let (answer, _) = run(
        &host,
        IpcRequest::SkinImport {
            bytes: canonical.bytes,
        },
    )
    .await;
    let id = data::<SkinEntry>(answer).id;
    let before = library(&host).await.active;
    let select = IpcRequest::SkinSelect { id: id.clone() };
    for round in 0..2 {
        let chosen: SkinLibrary = data(run(&host, select.clone()).await.0);
        assert!(chosen.trial.is_some(), "round {round}: on trial");
        let cursor = host.ctx.journal.head();
        let mut events = host.ctx.journal.subscribe(None);
        for window in REPORTING_WINDOWS {
            let answer = report(&host, failed(window, &id, image())).await;
            assert_eq!(status_of(&answer), None, "{answer:?}");
        }
        let _ = report(&host, failed(REPORTING_WINDOWS[1], &id, sheet())).await;
        for (index, window) in REPORTING_WINDOWS.into_iter().enumerate() {
            assert_eq!(
                next_failed(&mut events).await,
                (window.into(), id.clone(), image(), true, index == 0),
                "round {round}"
            );
        }
        assert_eq!(
            next_failed(&mut events).await,
            (
                REPORTING_WINDOWS[1].into(),
                id.clone(),
                sheet(),
                false,
                true
            ),
            "round {round}: the other cause gets its own Settings notice"
        );
        let trial_ends = host
            .ctx
            .journal
            .replay(cursor)
            .iter()
            .filter(|frame| {
                matches!(frame, StreamFrame::Event(event) if matches!(
                    event.event,
                    SubscriptionEvent::System(SystemEvent::SkinTrialChanged { trial: None })
                ))
            })
            .count();
        assert_eq!(trial_ends, 1, "round {round}: the trial ends once");
        let after = library(&host).await;
        assert!(after.trial.is_none(), "the trial ended");
        assert_eq!(shown(&host).await, before, "the stored choice is back");
    }
}
