//! The quick wipe's state reaches every frontend when its intent commits
//! (plan E7.1): the GUI registers the panic shortcut on
//! `QuickWipeChanged`, so a chord armed through the U1 review is live at
//! once, and a disarmed one is released at once, never at the next unlock
//! or lock.

use rekindle_ipc::protocol::{identity, quick_wipe, read, IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_types::intent::{IntentClass, IntentProof};
use rekindle_types::subscription_events::{StreamFrame, SubscriptionEvent, SystemEvent};
use rekindle_types::unlock::UnlockProof;

use super::{create_ann, offline_host};
use crate::host::Host;

/// Send `request`, which the gate holds as Protected, and commit it with
/// Ann's passphrase.
async fn commit_protected(host: &Host, request: IpcRequest) -> IpcResponse {
    let review = match host.call(Caller::shell(), request).await {
        IpcResponse::IntentRequired(review) => review,
        other => panic!("expected a review, got {other:?}"),
    };
    assert_eq!(review.class, IntentClass::Protected);
    let commit = IpcRequest::IntentCommit {
        intent_id: review.intent_id,
        proof: IntentProof::Passphrase(rekindle_test_fixtures::PASSPHRASE.to_string().into()),
    };
    host.call(Caller::shell(), commit).await
}

/// The `QuickWipeChanged` events the stream holds now.
async fn quick_wipe_changes(
    stream: &mut rekindle_events::EventStream,
) -> Vec<(bool, Option<String>)> {
    let mut changes = Vec::new();
    while let Ok(Some(frame)) =
        tokio::time::timeout(std::time::Duration::from_millis(50), stream.next()).await
    {
        if let StreamFrame::Event(sequenced) = frame {
            if let SubscriptionEvent::System(SystemEvent::QuickWipeChanged { armed, shortcut }) =
                sequenced.event
            {
                changes.push((armed, shortcut));
            }
        }
    }
    changes
}

#[tokio::test]
async fn committing_arm_and_disarm_publishes_the_quick_wipe_state() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let mut events = host.ctx.journal.subscribe(None);

    let arm = quick_wipe::Arm {
        duress_passphrase: "duress".to_string().into(),
        shortcut: Some("CommandOrControl+Shift+F12".into()),
    };
    let armed = commit_protected(&host, arm.into()).await;
    assert_eq!(read::<quick_wipe::Arm>(armed).ok(), Some(()));
    assert_eq!(
        quick_wipe_changes(&mut events).await,
        vec![(true, Some("CommandOrControl+Shift+F12".to_string()))]
    );

    let disarmed = commit_protected(&host, quick_wipe::Disarm.into()).await;
    assert_eq!(read::<quick_wipe::Disarm>(disarmed).ok(), Some(()));
    assert_eq!(quick_wipe_changes(&mut events).await, vec![(false, None)]);
}

/// The duress passphrase at an unlock: everything of Ann's is deleted, and
/// the one who typed it is told what a wrong passphrase is told. On Linux
/// alone, where the runtime folder the wipe reaches can be the test's own.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_unlock_with_the_duress_passphrase_wipes_and_answers_as_a_wrong_one() {
    let dir = tempfile::tempdir().unwrap();
    // The wipe deletes the bus's key in the runtime folder: this test's own.
    let run = dir.path().join("run");
    std::fs::create_dir(&run).unwrap();
    std::env::set_var("XDG_RUNTIME_DIR", &run);
    let host = offline_host(&dir).await;
    let ann = create_ann(&host).await.public_key;
    let arm = quick_wipe::Arm {
        duress_passphrase: "duress".to_string().into(),
        shortcut: None,
    };
    let armed = commit_protected(&host, arm.into()).await;
    assert_eq!(read::<quick_wipe::Arm>(armed).ok(), Some(()));
    let locked = host.call(Caller::shell(), identity::Lock.into()).await;
    assert_eq!(read::<identity::Lock>(locked).ok(), Some(()));

    let unlock = |passphrase: &str| {
        let unlock = identity::Unlock {
            identity: ann.clone(),
            proof: UnlockProof::passphrase(passphrase),
        };
        host.call(Caller::shell(), unlock.into())
    };
    let root = &host.ctx.root;
    let IpcResponse::Error { code, message, .. } = unlock("a wrong one").await else {
        panic!("a wrong passphrase opened her identity");
    };
    assert!(
        root.identity_db(&ann).exists(),
        "a wrong one deletes nothing"
    );

    let IpcResponse::Error {
        code: duress_code,
        message: duress_message,
        ..
    } = unlock("duress").await
    else {
        panic!("the duress passphrase opened her identity");
    };
    assert_eq!((duress_code, duress_message), (code, message));
    assert!(!root.identity_db(&ann).exists(), "her messages");
    assert!(!root.identity_vault(&ann).exists(), "her keys");
    assert!(!root.registry().exists(), "that she was here");
}
