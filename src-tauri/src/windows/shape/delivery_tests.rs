use super::*;

#[tokio::test]
async fn validated_content_wins_over_an_expired_opening_gate() {
    let skin = Arc::new(SkinApplied {
        id: "builtin:test".to_owned(),
        base: rekindle_types::dto::skin::SkinBase::Dark,
        tokens_href: "skin://localhost/test/tokens.css".to_owned(),
        regions: Vec::new(),
        images: Vec::new(),
        frame_images: std::collections::BTreeMap::new(),
        palette: Vec::new(),
        shells: Vec::new(),
        title_logo: None,
    });
    let (_delivery, receiver) = watch::channel(Delivery::Ready(skin));
    let got = wait_validated(receiver, std::future::ready(Ok(Some("Opening expired"))))
        .await
        .unwrap();
    assert_eq!(got.id, "builtin:test");
}

#[tokio::test]
async fn the_get_skin_delivery_preserves_the_hosts_error() {
    let fixture = crate::test_support::TestHost::start().await;
    let skins = fixture.host.root().create_skins_dir().unwrap();
    std::fs::write(skins.join("login.json"), br#"{"skin":"builtin:missing"}"#).unwrap();

    let error = crate::host_call::call::<SkinApplied>(
        &fixture.state,
        rekindle_ipc::protocol::IpcRequest::SkinGet { id: None },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&error, CommandError::Failed { code: 500, message, .. }
        if message.contains("login.json names \"builtin:missing\""))
    );
    let (delivery, receiver) = watch::channel(Delivery::Pending);
    let get = tokio::spawn(wait_validated(receiver, std::future::pending()));
    delivery.send_replace(Delivery::Failed(error.clone()));
    assert_eq!(get.await.unwrap(), Err(error));
    fixture.shutdown().await;
}
