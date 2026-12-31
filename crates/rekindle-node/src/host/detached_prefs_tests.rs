//! A local preference change is taken while the network is detached: the
//! request is stored here and sends nothing, so it never waits for Veilid
//! to attach. Right after an unlock the lifecycle is Detached until the
//! node's first attach (one to three seconds), and a user who turns read
//! receipts off then must never be refused.

use rekindle_ipc::protocol::{preferences, servers, IpcRequest, IpcResponse, ServersRequest};
use rekindle_types::game_server::ServerAddress;

use super::direct_tests::ann;
use super::game_totals_tests::run;
use super::test_fixtures::ask;
use super::Host;
use crate::daemon::DaemonState;

/// Ann unlocked, then the network detached.
async fn detached(dir: &tempfile::TempDir) -> std::sync::Arc<Host> {
    let (host, _owner) = ann(dir).await;
    host.ctx
        .lifecycle
        .transition(DaemonState::Detached)
        .unwrap();
    assert_eq!(host.ctx.lifecycle.state(), DaemonState::Detached);
    host
}

fn data(answer: IpcResponse) -> serde_json::Value {
    match answer {
        IpcResponse::Ok { data, .. } => data,
        other => panic!("refused while detached: {other:?}"),
    }
}

/// The stored preferences, read back from the database.
async fn stored(host: &Host) -> rekindle_types::preferences::Preferences {
    let (db, owner) = (
        host.ctx.require_db().unwrap(),
        host.ctx.require_owner().unwrap(),
    );
    db.call(move |conn| rekindle_db::repo::preferences::load(conn, &owner))
        .await
        .unwrap()
}

#[tokio::test]
async fn auto_away_is_set_while_the_network_is_detached() {
    let dir = tempfile::tempdir().unwrap();
    let host = detached(&dir).await;
    let prefs = ask(&host, preferences::SetAutoAway { minutes: 0 }).await;
    assert_eq!(prefs.auto_away_minutes, 0);
    assert_eq!(stored(&host).await.auto_away_minutes, 0, "stored");
}

#[tokio::test]
async fn read_receipts_are_turned_off_while_the_network_is_detached() {
    let dir = tempfile::tempdir().unwrap();
    let host = detached(&dir).await;
    // Off is the default: turned on first, so off is a change that is stored.
    let (answer, _) = run(&host, preferences::SetReadReceiptsEnabled { enabled: true }).await;
    assert_eq!(data(answer)["readReceiptsEnabled"], true);
    assert!(stored(&host).await.read_receipts_enabled, "on stored");
    let (answer, _) = run(
        &host,
        preferences::SetReadReceiptsEnabled { enabled: false },
    )
    .await;
    assert_eq!(data(answer)["readReceiptsEnabled"], false);
    assert!(!stored(&host).await.read_receipts_enabled, "off stored");
}

#[tokio::test]
async fn the_activity_log_setting_is_taken_while_the_network_is_detached() {
    let dir = tempfile::tempdir().unwrap();
    let host = detached(&dir).await;
    let prefs = ask(&host, preferences::SetKeepActivityLog { enabled: false }).await;
    assert!(!prefs.keep_activity_log);
    assert!(!stored(&host).await.keep_activity_log, "stored");
}

#[tokio::test]
async fn a_favourite_server_is_added_and_removed_while_the_network_is_detached() {
    let dir = tempfile::tempdir().unwrap();
    let host = detached(&dir).await;
    let server = ServerAddress::parse("198.51.100.2:27015").unwrap();
    let add = IpcRequest::Servers(ServersRequest::FavouriteAdd(servers::FavouriteAdd {
        game_id: 4181,
        server: server.clone(),
        label: "Scrims".into(),
    }));
    let added = data(run(&host, add).await.0);
    assert_eq!(added.as_array().map(Vec::len), Some(1), "{added}");
    let read = data(
        run(
            &host,
            IpcRequest::Servers(ServersRequest::FavouritesGet(servers::FavouritesGet)),
        )
        .await
        .0,
    );
    assert_eq!(read[0]["address"], "198.51.100.2:27015", "read back");

    let remove = IpcRequest::Servers(ServersRequest::FavouriteRemove(servers::FavouriteRemove {
        game_id: 4181,
        server,
    }));
    let removed = data(run(&host, remove).await.0);
    assert_eq!(removed.as_array().map(Vec::len), Some(0), "{removed}");
}
