//! The clearance refusal names its real reason (plan D1, live R5-4): a
//! client's clearance lasts from unlock to lock, so a refused client finds
//! either no identity unlocked or a key the identity does not trust.

use rekindle_ipc::message::SecurityLevel;
use rekindle_ipc::protocol::{friend, host, IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, ConnId, HostApi};

use crate::host::gate::tests::host_with_identity as locked_host;
use crate::host::Host;

/// A bus client with `key`, at the clearance the registry gives it.
async fn client(host: &Host, conn: u64, key: [u8; 32]) -> Caller {
    let clearance = host
        .ctx
        .registry
        .read()
        .await
        .lookup(&key)
        .map_or(SecurityLevel::Open, |found| found.security_level);
    Caller {
        conn: ConnId::Bus(conn),
        clearance,
        verified_name: None,
        static_key: Some(key),
    }
}

#[tokio::test]
async fn scoped_grants_restore_on_unlock_and_revocation_survives_reload() {
    use crate::daemon::clients;
    use rekindle_ipc::message::AgentType;
    use rekindle_ipc::protocol::AgentCapability;

    let dir = tempfile::tempdir().unwrap();
    let (host, identity) = locked_host(&dir).await;
    let unlock = IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
        identity,
        proof: rekindle_types::unlock::UnlockProof::Passphrase(
            rekindle_test_fixtures::PASSPHRASE.into(),
        ),
    });
    let result = host.call(Caller::shell(), unlock.clone()).await;
    assert!(!matches!(result, IpcResponse::Error { .. }), "{result:?}");
    let key = [0xab; 32];
    let request = IpcRequest::from(host::AgentRegister {
        public_key: hex::encode(key).to_uppercase(),
        name: "reader".into(),
        agent_type: AgentType::Bot,
        capabilities: vec!["friends:read".into()],
    });
    let refused = host
        .call(client(&host, 8, key).await, request.clone())
        .await;
    assert!(
        matches!(refused, IpcResponse::Error { code: 403, .. }),
        "{refused:?}"
    );
    let review = match host.call(Caller::shell(), request).await {
        IpcResponse::IntentRequired(review) => review,
        other => panic!("registration must require Host review: {other:?}"),
    };
    assert!(host.ctx.registry.read().await.lookup(&key).is_none());
    assert!(review.subject.label().contains("friends:read"));
    assert_eq!(
        review.proof,
        rekindle_types::intent::ProofRequired::Passphrase
    );
    let refused = host
        .call(
            Caller::shell(),
            IpcRequest::IntentCommit {
                intent_id: review.intent_id,
                proof: rekindle_types::intent::IntentProof::Acknowledged,
            },
        )
        .await;
    assert!(
        matches!(refused, IpcResponse::Error { code: 401, .. }),
        "{refused:?}"
    );
    assert!(host.ctx.registry.read().await.lookup(&key).is_none());
    let answer = host
        .call(
            Caller::shell(),
            IpcRequest::IntentCommit {
                intent_id: review.intent_id,
                proof: rekindle_types::intent::IntentProof::Passphrase(
                    rekindle_test_fixtures::PASSPHRASE.to_owned().into(),
                ),
            },
        )
        .await;
    assert!(matches!(answer, IpcResponse::Ok { .. }), "{answer:?}");
    let duplicate = clients::register_agent(
        &host.ctx,
        &hex::encode(key),
        "replacement",
        AgentType::Bot,
        &["friends:write".into()],
    )
    .await
    .unwrap_err();
    assert_eq!(duplicate.code, 409);
    let other_key = [0xac; 32];
    let duplicate = clients::register_agent(
        &host.ctx,
        &hex::encode(other_key),
        "reader",
        AgentType::Bot,
        &["friends:write".into()],
    )
    .await
    .unwrap_err();
    assert_eq!(duplicate.code, 409);
    assert!(host.ctx.registry.read().await.lookup(&other_key).is_none());
    // Knowledge of the unlock proof never silently widens an existing scoped key.
    clients::register_unlocking_client(&host.ctx, &key)
        .await
        .unwrap();
    {
        let registry = host.ctx.registry.read().await;
        let grant = registry.lookup(&key).unwrap();
        assert_eq!(grant.security_level, SecurityLevel::Agent);
        assert!(grant.permits(Some(AgentCapability::FriendsRead)));
        assert!(!grant.permits(Some(AgentCapability::FriendsWrite)));
        assert!(!grant.permits(None));
    }
    let answer = host
        .call(
            Caller::shell(),
            IpcRequest::from(rekindle_ipc::protocol::identity::Lock),
        )
        .await;
    assert!(!matches!(answer, IpcResponse::Error { .. }), "{answer:?}");
    assert_eq!(client(&host, 8, key).await.clearance, SecurityLevel::Open);
    let answer = host.call(Caller::shell(), unlock).await;
    assert!(!matches!(answer, IpcResponse::Error { .. }), "{answer:?}");
    assert_eq!(client(&host, 8, key).await.clearance, SecurityLevel::Agent);
    clients::revoke(&host.ctx, "reader").await.unwrap();
    clients::unload(&host.ctx).await;
    clients::load(&host.ctx).await.unwrap();
    assert_eq!(client(&host, 8, key).await.clearance, SecurityLevel::Open);
}

#[tokio::test]
async fn failed_durable_grant_write_never_installs_live_authority() {
    let dir = tempfile::tempdir().unwrap();
    let (host, _) = locked_host(&dir).await;
    let key = [0xad; 32];
    let error = crate::daemon::clients::register_agent(
        &host.ctx,
        &hex::encode(key),
        "reader",
        rekindle_ipc::message::AgentType::Bot,
        &["friends:read".into()],
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, 500);
    assert!(host.ctx.registry.read().await.lookup(&key).is_none());
    assert!(host.ctx.unlocked_clients.lock().is_empty());
}

fn refusal(answer: IpcResponse) -> (u32, String, String) {
    match answer {
        IpcResponse::Error {
            code,
            message,
            remediation,
        } => (code, message, remediation.unwrap_or_default()),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn a_client_refused_on_a_locked_daemon_is_told_no_identity_is_unlocked() {
    let dir = tempfile::tempdir().unwrap();
    let (host, ann) = locked_host(&dir).await;
    let cli = [0x31; 32];

    // A daemon starts locked: the refusal says so, not that the client
    // lacks trust.
    let (code, message, remediation) = refusal(
        host.call(client(&host, 1, cli).await, IpcRequest::from(friend::List))
            .await,
    );
    assert_eq!(code, 403);
    assert!(message.contains("this daemon holds none"), "{message}");
    assert!(remediation.contains("rekindle unlock"), "{remediation}");

    // The unlock registers the unlocking client (this offline host takes
    // its unlock from the shell, so the client is registered as a bus
    // unlock registers it), and it keeps its clearance while the identity
    // stays unlocked.
    let unlock = IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
        identity: ann,
        proof: rekindle_types::unlock::UnlockProof::Passphrase(
            rekindle_test_fixtures::PASSPHRASE.into(),
        ),
    });
    let answer = host.call(Caller::shell(), unlock).await;
    assert!(!matches!(answer, IpcResponse::Error { .. }), "{answer:?}");
    crate::daemon::clients::register_unlocking_client(&host.ctx, &cli)
        .await
        .unwrap();
    let raised = client(&host, 2, cli).await;
    assert_eq!(raised.clearance, SecurityLevel::Admin);
    let answer = host.call(raised, IpcRequest::from(friend::List)).await;
    assert!(!matches!(answer, IpcResponse::Error { .. }), "{answer:?}");

    // Another key on the unlocked identity is untrusted, and told that.
    let (code, message, _) = refusal(
        host.call(
            client(&host, 3, [0x32; 32]).await,
            IpcRequest::from(friend::List),
        )
        .await,
    );
    assert_eq!(code, 403);
    assert!(
        message.contains("does not trust this client's key"),
        "{message}"
    );

    // A lock (as a restart does) ends every client's clearance; the
    // refusal names the lock again.
    let answer = host
        .call(
            Caller::shell(),
            IpcRequest::from(rekindle_ipc::protocol::identity::Lock),
        )
        .await;
    assert!(!matches!(answer, IpcResponse::Error { .. }), "{answer:?}");
    let lowered = client(&host, 4, cli).await;
    assert_eq!(lowered.clearance, SecurityLevel::Open);
    let (_, message, _) = refusal(host.call(lowered, IpcRequest::from(friend::List)).await);
    assert!(message.contains("this daemon holds none"), "{message}");
}
