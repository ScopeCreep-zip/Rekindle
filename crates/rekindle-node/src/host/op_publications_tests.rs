//! `community info` serves where our governance ops not yet landed stand,
//! from the same Host function the window's view reads (one source: the
//! CLI and TUI get exactly the window's state).

use std::sync::Arc;

use rekindle_ipc::protocol::community::lifecycle::CommunityInfo;
use rekindle_ipc::protocol::Handle as _;
use rekindle_secrets::ed25519_dalek::SigningKey;
use rekindle_types::display::CommunityDetail;

use super::{
    create_ann, meta, offline_host, seed_registry_community, signed_chain, CREATOR_RECORD,
};
use crate::daemon::dispatch::community::Communities;
use crate::host::adapters::governance::HostGovernance;

/// `c1`'s detail, as `community info` answers it.
async fn info_of_c1(host: &crate::host::Host) -> CommunityDetail {
    let info = CommunityInfo {
        anchor: "c1".into(),
    };
    (Communities::of(&host.ctx).handle(info).await).expect("c1 is held")
}

#[tokio::test]
async fn info_serves_the_windows_op_publications_until_the_op_lands() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    super::load_membership(&host);
    let key = SigningKey::from_bytes(&[0xbb; 32]);
    let op = signed_chain("c1", &key, CREATOR_RECORD, vec![meta("C")]).remove(0);
    let ops = (host.ctx.outbox.governance_ops()).expect("the unlocked Host runs its outbox");
    ops.queue("c1", CREATOR_RECORD, op.encoded.clone())
        .await
        .unwrap();

    let info = info_of_c1(&host).await;
    let pending = info.op_publications;
    assert_eq!(pending.len(), 1, "the queued op stands: {pending:?}");
    let (id, state) = pending.iter().next().unwrap();
    assert_eq!(id, &hex::encode(op.hash.0));
    assert_eq!(
        serde_json::to_value(state).unwrap(),
        serde_json::json!({ "kind": "pending" })
    );
    let views = HostGovernance::new(Arc::clone(&host.ctx))
        .community_views()
        .await;
    assert_eq!(
        views[0].op_publications, pending,
        "info and the window read one state"
    );

    ops.settle_mirrored("c1", std::slice::from_ref(id))
        .await
        .unwrap();
    let info = info_of_c1(&host).await;
    assert!(info.op_publications.is_empty(), "a landed op leaves");
    host.shutdown().await.unwrap();
}

/// Info's key generation is the window view's, and advances with it when
/// a rotation's bump merges (the projection every merged
/// `MEKGenerationBump` runs).
#[tokio::test]
async fn info_serves_the_windows_key_generation_through_a_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    super::load_membership(&host);
    let merge_at = |mek_generation| {
        let gov = rekindle_governance::state::GovernanceState {
            mek_generation,
            ..rekindle_governance::state::GovernanceState::default()
        };
        let mut map = host.ctx.communities.map().write();
        crate::host::adapters::governance::projection::project(map.get_mut("c1").unwrap(), gov);
    };
    for generation in [2, 3] {
        merge_at(generation);
        let info = info_of_c1(&host).await;
        let views = HostGovernance::new(Arc::clone(&host.ctx))
            .community_views()
            .await;
        assert_eq!(views[0].mek_generation, generation);
        assert_eq!(
            info.mek_generation, generation,
            "info and the window read one generation"
        );
    }
    host.shutdown().await.unwrap();
}
