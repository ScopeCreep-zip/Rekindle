use rekindle_ipc::protocol::{read, skin, IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_types::dto::skin_action::SkinAction;
use rekindle_types::dto::skin_run::{SkinPressed, SkinSelection};
use rekindle_types::intent::{
    IntentClass, IntentId, IntentKind, IntentReview, Notifies, ProofRequired, Reversibility,
    Subject,
};

use super::HeldPresses;
use crate::host::test_fixtures::{create_ann, offline_host};

fn pressed(response: IpcResponse) -> SkinPressed {
    read::<skin::RunAction>(response).expect("a press's answer")
}

fn review(intent_id: IntentId) -> IntentReview {
    IntentReview {
        intent_id,
        kind: IntentKind::OpenExternalUrl,
        class: IntentClass::TrustChanging,
        subject: Subject::Named {
            name: "a site".into(),
        },
        facts: Vec::new(),
        escalations: Vec::new(),
        reversibility: Reversibility::Never,
        notifies: Notifies::Nobody,
        proof: ProofRequired::Acknowledge,
        expires_at_ms: 0,
        acknowledgement: None,
        cancel_sends: false,
    }
}

/// A feature held for review is noted by the review's id, and the answer to
/// its commit is the press's: the same type the press answers at once.
#[test]
fn a_held_feature_answers_as_a_press_at_its_commit() {
    let held = HeldPresses::default();
    let first = IntentId::v7(1, [1; 10]);
    let asked = held.pressed("LinkOpen", IpcResponse::IntentRequired(review(first)));
    assert!(matches!(asked, IpcResponse::IntentRequired(_)));
    assert_eq!(held.request_of(first), Some("LinkOpen"));

    // The commit's facts changed, so the gate asks again under another id.
    let again = IntentId::v7(2, [2; 10]);
    let asked = held.pressed("LinkOpen", IpcResponse::IntentRequired(review(again)));
    assert!(matches!(asked, IpcResponse::IntentRequired(_)));
    assert_eq!(held.request_of(again), Some("LinkOpen"));

    let committed = held.pressed("LinkOpen", IpcResponse::ok(&()));
    assert_eq!(
        pressed(committed),
        SkinPressed::Requested {
            request: "LinkOpen".into(),
            value: serde_json::Value::Null,
        }
    );

    // A refusal reaches the window as it is.
    let refused = held.pressed("LinkOpen", IpcResponse::error(403, "no"));
    assert!(matches!(refused, IpcResponse::Error { code: 403, .. }));

    held.cancelled(first);
    assert_eq!(held.request_of(first), None);
    held.clear();
    assert_eq!(held.request_of(again), None);
}

/// A press that is a feature answers `Requested` with the feature's name
/// and value, also when the feature locks the identity on its way.
#[tokio::test]
async fn a_feature_press_answers_as_a_press() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let press = |action| {
        IpcRequest::from(skin::RunAction::press(
            "buddy-list".into(),
            "node".into(),
            action,
        ))
    };

    let listed = host
        .call(Caller::shell(), press(SkinAction::DownloadInfo))
        .await;
    let SkinPressed::Requested { request, value } = pressed(listed) else {
        panic!("the transfer list is a feature");
    };
    assert_eq!(request, "TransferList");
    assert!(value.is_array(), "{value}");

    let logged_off = host.call(Caller::shell(), press(SkinAction::LogOff)).await;
    let SkinPressed::Requested { request, .. } = pressed(logged_off) else {
        panic!("logging off is a feature");
    };
    assert_eq!(request, "Logout");
}

/// A press the shell runs answers `Run`.
#[tokio::test]
async fn a_shell_press_answers_its_run() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let select = skin::SelectionSet {
        window: "buddy-list".into(),
        selection: Some(SkinSelection::Friend {
            public_key: "aa".repeat(32),
        }),
    };
    let selected = host.call(Caller::shell(), select.into()).await;
    assert!(matches!(selected, IpcResponse::Ok { .. }), "{selected:?}");

    let press = skin::RunAction::press("buddy-list".into(), "node".into(), SkinAction::Minimize);
    let answered = host.call(Caller::shell(), press.into()).await;
    assert!(
        matches!(pressed(answered), SkinPressed::Run(_)),
        "a window operation is the shell's"
    );
}
