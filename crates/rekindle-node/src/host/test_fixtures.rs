//! The public Host test fixture (plan GI3): an offline Host over a temp
//! root, an unlocked identity, and the community state the gates judge,
//! built here where `Host.ctx` is visible. This crate's own tests call it,
//! and so do the desktop's relay tests and the terminal client's driver
//! through the `test-fixtures` feature, which only `[dev-dependencies]`
//! turn on: no production build compiles this module.

use std::sync::Arc;

use rekindle_db::paths::DataRoot;
use rekindle_governance::state::GovernanceState;
use rekindle_ipc::protocol::{read, Request};
use rekindle_ipc::{Caller, HostApi};
use rekindle_types::id::PseudonymKey;

use super::community::{CommunityState, OwnRemoval};
use super::shell_hooks::ShellHooks;
use super::{claim, Host, HostConfig, HostStores, TransportSource};

/// A data root laid out under `dir` (nothing created).
#[must_use]
pub fn temp_root(dir: &tempfile::TempDir) -> DataRoot {
    DataRoot::under(dir.path())
}

/// Number `seq` of an author's stream, in the first epoch it was given out in.
#[must_use]
pub fn in_stream(seq: u64) -> rekindle_types::epoch::StreamPlace {
    rekindle_types::epoch::StreamPlace {
        epoch: rekindle_types::epoch::Epoch::restored(1),
        seq,
    }
}

/// The messages of a page.
///
/// # Panics
/// If the answer is a reset.
#[must_use]
pub fn messages_of<T>(page: rekindle_types::history_place::HistoryPage<T>) -> Vec<T> {
    match page {
        rekindle_types::history_place::HistoryPage::Messages { messages, .. } => messages,
        rekindle_types::history_place::HistoryPage::Reset => panic!("the history was reset"),
    }
}

/// Begin the next epoch of `host`'s events, as an unlock or a lock does.
pub fn next_session(host: &Host) {
    let begun = host.ctx.clock.begin_host_epoch().unwrap();
    host.ctx.journal.begin(begun.epoch);
}

/// A started Host over `dir` with its own empty stores and no node.
///
/// # Panics
/// If the root cannot be claimed or the Host does not start.
pub async fn offline_host(dir: &tempfile::TempDir) -> Arc<Host> {
    offline_host_with(dir, None).await
}

/// [`offline_host`] with the shell's hooks (`None`: the daemon's mode).
///
/// # Panics
/// If the root cannot be claimed or the Host does not start.
pub async fn offline_host_with(
    dir: &tempfile::TempDir,
    shell: Option<Arc<dyn ShellHooks>>,
) -> Arc<Host> {
    offline_host_on(dir, HostStores::default(), shell).await
}

/// A started Host over `dir` and the caller's `stores` (the desktop passes
/// its `AppState::host_stores()`, so the Host and the shell share one
/// community store and database handle), with no node.
///
/// # Panics
/// If the root cannot be claimed or the Host does not start.
pub async fn offline_host_on(
    dir: &tempfile::TempDir,
    stores: HostStores,
    shell: Option<Arc<dyn ShellHooks>>,
) -> Arc<Host> {
    started(dir, stores, shell, false).await
}

/// [`offline_host`] that serves the bus, for a frontend's tests. The bus is
/// this process's (`rekindle_ipc::runtime_dir`), so one is served at a time.
///
/// # Panics
/// If the root cannot be claimed or the Host does not start.
pub async fn served_host(dir: &tempfile::TempDir) -> Arc<Host> {
    started(dir, HostStores::default(), None, true).await
}

async fn started(
    dir: &tempfile::TempDir,
    stores: HostStores,
    shell: Option<Arc<dyn ShellHooks>>,
    serve_bus: bool,
) -> Arc<Host> {
    Host::start(HostConfig {
        root: claim(temp_root(dir), Arc::new(rekindle_utils::SystemClock)).unwrap(),
        stores,
        transport: TransportSource::Offline,
        serve_bus,
        rng: Arc::new(rekindle_utils::OsRandom),
        idle: Arc::new(rekindle_idle::OsIdle),
        server_query: Arc::new(rekindle_game_detect::server_query::UdpServerQuery),
        shell,
    })
    .await
    .unwrap()
}

/// `request`'s own answer, asked through the window.
///
/// # Panics
/// If the Host refuses it or holds it for review.
pub async fn ask<R: Request>(host: &Host, request: R) -> R::Answer {
    read::<R>(host.call(Caller::shell(), request.into()).await)
        .unwrap_or_else(|other| panic!("{}: {other:?}", R::NAME))
}

/// Create Ann through the window, which unlocks her.
///
/// # Panics
/// If the Host refuses the create.
pub async fn create_ann(host: &Host) -> rekindle_types::dto::identity::IdentityView {
    ask(
        host,
        rekindle_ipc::protocol::identity::Create {
            display_name: Some("Ann".into()),
            passphrase: rekindle_test_fixtures::PASSPHRASE.into(),
        },
    )
    .await
}

/// Bob, an accepted friend of `owner`'s.
///
/// # Panics
/// If no identity is unlocked or the row is not written.
pub async fn befriend(host: &Host, owner: &str, bob: &str) {
    let (owner, bob) = (owner.to_owned(), bob.to_owned());
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| rekindle_db::repo::friends::insert_accepted(conn, &owner, &bob, "Bob", 1))
        .await
        .unwrap();
}

/// A new key for a friend.
#[must_use]
pub fn friend_key() -> String {
    hex::encode(rekindle_crypto::Identity::generate().public_key_bytes())
}

/// A DM `owner` received from `friend`, stored as its arrival stores it.
///
/// # Panics
/// If no identity is unlocked or the row is not written.
pub async fn receive_dm(host: &Host, owner: &str, friend: &str, body: &str) {
    use rekindle_types::message::{ConversationType, SendState};
    let (owner, friend, body) = (owner.to_owned(), friend.to_owned(), body.to_owned());
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            rekindle_db::repo::messages::insert_dm(
                conn,
                &rekindle_db::repo::messages::NewDm {
                    owner_key: &owner,
                    peer_key: &friend,
                    conversation_type: ConversationType::Dm,
                    sender_key: &friend,
                    body: &body,
                    time: rekindle_types::hybrid_time::HybridTime::unordered(1_000),
                    message_id: "m-1",
                    reply_to: None,
                    send_state: SendState::Delivered,
                    stream_place: Some(in_stream(1)),
                    expire_seconds: 0,
                    expire_at: None,
                },
            )
        })
        .await
        .unwrap();
}

/// Ask the Host's friend adapter to raise a session-reinitiation review.
///
/// # Panics
/// The host must have an unlocked identity.
pub async fn hold_reinitiation(host: &Host, peer: String) {
    use rekindle_transport::operations::friend::{BackendHold, FriendHost};
    super::adapters::friends::HostFriends::of(&host.ctx)
        .hold_backend_intent(BackendHold::SessionReinitiate { peer })
        .await
        .unwrap();
}

/// Ann's community `c1` in the store with a member registry, and its row,
/// which holds her pseudonym as a join stores it.
///
/// # Panics
/// If no identity is unlocked or the row is not written.
pub async fn seed_registry_community(host: &Host, owner: &str) {
    host.ctx.communities.map().write().insert(
        "c1".into(),
        CommunityState {
            member_registry_key: Some("registry".into()),
            ..CommunityState::new("c1")
        },
    );
    let secret = host.ctx.identity_secret().expect("an unlocked identity");
    let pseudonym = rekindle_crypto::group::pseudonym::derive_community_pseudonym(&secret, "c1");
    let pseudonym = hex::encode(pseudonym.verifying_key().as_bytes());
    let owner = owner.to_string();
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            rekindle_db::repo::communities::insert_if_absent(
                conn,
                &owner,
                &rekindle_db::repo::communities::NewCommunity {
                    id: "c1",
                    name: "C",
                    joined_at: 1,
                    my_pseudonym_key: &pseudonym,
                    mek_generation: 0,
                    member_registry_key: Some("registry"),
                    my_subkey_index: None,
                },
            )
        })
        .await
        .unwrap();
}

/// Ann's membership of `c1`, so a request finds it and a write takes its
/// next Lamport clock.
///
/// # Panics
/// If no identity is unlocked.
pub fn load_membership(host: &Host) {
    let membership = rekindle_transport::session::CommunityMembership {
        anchor: "c1".into(),
        pseudonym_key: "cd".repeat(32),
        registry_key: "registry".into(),
        slot_index: 0,
        community_name: "C".into(),
        slot_seed: None,
        segment_index: None,
        mek_generation: 0,
    };
    let mut session = host.ctx.session.write();
    let session = session.as_mut().expect("Ann is unlocked");
    session.communities.insert("c1".into(), membership);
}

/// `community_id`'s merged governance state: `member` holds a creator seat,
/// so every permission the Host's control gates check (plan GI4).
pub fn seat_creator(host: &Host, community_id: &str, member: &PseudonymKey) {
    let mut state = GovernanceState::default();
    state.creators.insert(member.clone());
    host.ctx
        .communities
        .set_governance_state(community_id, state);
}

/// `community_id`'s merged governance state: `author` banned, so departed
/// (the gate counts the left, the removed and the banned alike).
pub fn mark_departed(host: &Host, community_id: &str, author: &PseudonymKey) {
    let mut state = GovernanceState::default();
    state.bans.insert(author.clone());
    host.ctx
        .communities
        .set_governance_state(community_id, state);
}

/// Our own removal from `community_id` noted, as a merged removal notes it.
pub fn note_own_removal(host: &Host, community_id: &str) {
    host.ctx.communities.note_own_removal(
        community_id,
        OwnRemoval {
            banned: false,
            by: None,
            by_name: None,
            reason: None,
        },
    );
}
