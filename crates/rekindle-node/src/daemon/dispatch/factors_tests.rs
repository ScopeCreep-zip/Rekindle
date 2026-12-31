use rekindle_ipc::protocol::{factor, identity, read, IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_types::intent::IntentProof;
use rekindle_types::unlock::{EnrolledFactor, FactorId, UnlockProof};
use zeroize::Zeroizing;

use crate::host::test_fixtures::{create_ann, offline_host};
use crate::host::Host;

const GONE: [u8; 32] = [1; 32];
const STAYS: [u8; 32] = [2; 32];

/// Enrol the key `id` for the unlocked identity. The signature is what the
/// client's agent would have given.
fn enrol(host: &Host, id: [u8; 32]) {
    let key = EnrolledFactor::SshKey {
        id,
        public_key: format!("ssh-ed25519 key-{}", id[0]),
    };
    let vault = host.ctx.vault.lock();
    vault
        .as_ref()
        .unwrap()
        .enrol_factor(&key, &[id[0]; 64])
        .unwrap();
}

/// Send `request`, and commit its review with the passphrase.
async fn protected(host: &Host, request: IpcRequest) -> IpcResponse {
    match host.call(Caller::shell(), request).await {
        IpcResponse::IntentRequired(review) => {
            let passphrase = rekindle_test_fixtures::PASSPHRASE.to_string().into();
            let commit = IpcRequest::IntentCommit {
                intent_id: review.intent_id,
                proof: IntentProof::Passphrase(passphrase),
            };
            host.call(Caller::shell(), commit).await
        }
        other => other,
    }
}

fn unlock_by(identity: &str, id: [u8; 32]) -> IpcRequest {
    identity::Unlock {
        identity: identity.to_owned(),
        proof: UnlockProof::Factor {
            id: FactorId::SshKey(id),
            secret: Zeroizing::new(vec![id[0]; 64]),
        },
    }
    .into()
}

#[tokio::test]
async fn a_revoked_key_unlocks_nothing_and_the_other_key_still_does() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let ann = create_ann(&host).await;
    enrol(&host, GONE);
    enrol(&host, STAYS);

    let answer = protected(
        &host,
        factor::Revoke {
            factor: FactorId::SshKey(GONE),
        }
        .into(),
    )
    .await;
    assert!(matches!(answer, IpcResponse::Ok { .. }), "{answer:?}");
    assert!(!host.ctx.vault.lock().as_ref().unwrap().is_unfinished());
    let listed = host.call(Caller::shell(), factor::List.into()).await;
    let keys = read::<factor::List>(listed).expect("the keys are listed");
    assert_eq!(
        keys.iter().map(EnrolledFactor::id).collect::<Vec<_>>(),
        [FactorId::SshKey(STAYS)]
    );

    host.call(Caller::shell(), identity::Lock.into()).await;
    let refused = host
        .call(Caller::shell(), unlock_by(&ann.public_key, GONE))
        .await;
    assert!(matches!(refused, IpcResponse::Error { .. }), "{refused:?}");
    let opened = host
        .call(Caller::shell(), unlock_by(&ann.public_key, STAYS))
        .await;
    assert!(matches!(opened, IpcResponse::Ok { .. }), "{opened:?}");
}
