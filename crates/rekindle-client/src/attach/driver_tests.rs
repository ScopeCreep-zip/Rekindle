use super::*;

#[tokio::test]
async fn incompatible_service_keeps_both_build_identities_at_the_failure() {
    let connect: Connector = Arc::new(|_| {
        Box::pin(async {
            Err(ClientError::BuildMismatch {
                client: "0.1.0 commit=aaa committed=2026-12-30T08:22:13+00:00 dirty".to_owned(),
                host: "0.1.0 commit=bbb committed=2026-12-29T08:22:13+00:00 clean".to_owned(),
            })
        })
    });
    let mut attached = Attached::new(None, connect);
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        loop {
            let _ = attached.next().await;
            if matches!(attached.attachment().state(), State::Ended(_)) {
                break;
            }
        }
    })
    .await
    .expect("deterministic failure");
    let evidence = attached.failure().expect("retained failure");
    for field in [
        "commit=aaa",
        "commit=bbb",
        "2026-12-30T08:22:13+00:00",
        "2026-12-29T08:22:13+00:00",
        "dirty",
        "clean",
    ] {
        assert!(evidence.contains(field), "missing {field}: {evidence}");
    }
}
