use super::*;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn the_three_sources_parse() {
    let invoke = "tauri::generate_handler![\n commands::auth::login,\n #[cfg(debug_assertions)]\n commands::auth::pqxdh_bundle_info,\n]";
    assert_eq!(
        tauri_commands(invoke),
        names(&["login", "pqxdh_bundle_info"])
    );
    let ipc = "pub enum IpcRequest { Unlock { passphrase: String }, \
             Community(CommunityRequest), Transfer(TransferRequest), \
             Servers(ServersRequest), Lock }";
    let community = "pub enum CommunityRequest { Moderation(ModerationRequest) } \
             pub enum ModerationRequest { Kick { target: String }, BanList }";
    let transfer = r#"pub enum TransferRequest { #[serde(rename = "TransferList")] List, Stop { id: String } }"#;
    let servers = r#"pub enum ServersRequest { #[serde(rename = "ServersView")] View, #[serde(rename = "RecentServerRemove")] RecentRemove { game_id: u32 } }"#;
    let domains = [
        ("transfer.rs".to_string(), transfer.to_string()),
        ("servers.rs".to_string(), servers.to_string()),
    ];
    assert_eq!(
        ipc_requests(ipc, &[community.to_string()], &domains).unwrap(),
        names(&[
            "Unlock",
            "Lock",
            "Kick",
            "BanList",
            "TransferList",
            "Stop",
            "ServersView",
            "RecentServerRemove"
        ])
    );
    let table = r#"pub(crate) const CORE_ROWS: &[(&str, Option<IntentKind>)] = &[("login", Some(IntentKind::Login)), ("Lock", None)]; pub const COMMAND_TABLE: &[&[(&str, Option<IntentKind>)]] = &[CORE_ROWS];"#;
    assert_eq!(table_names(table).unwrap(), names(&["login", "Lock"]));
}

/// A variant that carries a type expands to that type's leaves, never to
/// its own name, and a type no file declares fails by name.
#[test]
fn a_domain_expands_and_an_undeclared_one_fails() {
    let community = "pub enum CommunityRequest { Moderation(ModerationRequest) } \
             pub enum ModerationRequest { Kick { target: String } }";
    let servers = r#"pub enum ServersRequest { #[serde(rename = "ServersView")] View }"#;
    let domains = [("servers.rs".to_string(), servers.to_string())];
    let ipc = "pub enum IpcRequest { Community(CommunityRequest), Servers(ServersRequest) }";
    let leaves = ipc_requests(ipc, &[community.to_string()], &domains).unwrap();
    assert_eq!(leaves, names(&["Kick", "ServersView"]));
    let undeclared = ipc_requests(ipc, &[community.to_string()], &[]).unwrap_err();
    assert!(undeclared.to_string().contains("ServersRequest"));
    let no_community = "pub enum IpcRequest { Servers(ServersRequest), Lock }";
    let missing = ipc_requests(no_community, &[community.to_string()], &domains).unwrap_err();
    assert!(missing.to_string().contains("no `IpcRequest::Community`"));
}

/// A domain whose requests are types gives the name each `request!`
/// states, in the order `domain!` lists them; one it lists and no
/// `request!` declares fails by name.
#[test]
fn a_domain_of_request_types_gives_the_names_they_state() {
    let community = "pub enum CommunityRequest { Moderation(ModerationRequest) } \
             pub enum ModerationRequest { Kick { target: String } }";
    let ipc = "pub enum IpcRequest { Community(CommunityRequest), Lobby(LobbyRequest) }";
    let lobby = r#"
        request! {
            /// Leave "this" lobby.
            #[derive(Debug)]
            Leave { group_id: String },
            "LobbyLeave", Write, Authenticated, Some(ImWrite) => ()
        }
        request! {
            /// The lobby shown.
            Get,
            "LobbyGet", Query, Authenticated, None => Option<LobbyView>
        }
        domain! {
            /// A lobby request.
            LobbyRequest in Lobby { Get, Leave }
        }
    "#;
    let domains = [("lobby.rs".to_string(), lobby.to_string())];
    let leaves = ipc_requests(ipc, &[community.to_string()], &domains).unwrap();
    assert_eq!(leaves, names(&["Kick", "LobbyGet", "LobbyLeave"]));
    let unlisted = lobby.replace("{ Get, Leave }", "{ Get, Leave, Close }");
    let domains = [("lobby.rs".to_string(), unlisted)];
    let missing = ipc_requests(ipc, &[community.to_string()], &domains).unwrap_err();
    assert!(missing.to_string().contains("`Close`"));
    // A request with fields of the Host's own, after the `;`, is named the
    // same way; one declared without `request!` has no name and fails.
    let with_own = format!(
        "{}{}",
        lobby.replace("{ Get, Leave }", "{ Get, Leave, Close }"),
        r#"
        request! {
            /// Close it.
            Close { group_id: String; resolved: Option<Run> },
            "LobbyClose", Write, Authenticated, None => ()
        }
        "#
    );
    let domains = [("lobby.rs".to_string(), with_own)];
    let leaves = ipc_requests(ipc, &[community.to_string()], &domains).unwrap();
    assert_eq!(
        leaves,
        names(&["Kick", "LobbyGet", "LobbyLeave", "LobbyClose"])
    );
    let outside = format!(
        "{}{}",
        lobby.replace("{ Get, Leave }", "{ Get, Leave, Close }"),
        r#"
        pub struct Close;
        impl Request for Close { const NAME: &'static str = "LobbyClose"; }
        request!(@facts Close, "LobbyClose", Write, Authenticated, None => ());
        "#
    );
    let domains = [("lobby.rs".to_string(), outside)];
    let refused = ipc_requests(ipc, &[community.to_string()], &domains).unwrap_err();
    assert!(refused.to_string().contains("`Close`"));
}

/// Mutations: an unclassified command, an unclassified request, a
/// stale row and a duplicate row each fail.
#[test]
fn every_mismatch_is_reported() {
    let ok = compare(
        &names(&["login"]),
        &names(&["Lock"]),
        &names(&["login", "Lock"]),
    );
    assert_eq!(ok, [] as [std::string::String; 0]);
    let new_command = compare(
        &names(&["login", "kick"]),
        &names(&["Lock"]),
        &names(&["login", "Lock"]),
    );
    assert_eq!(new_command.len(), 1);
    assert!(new_command[0].contains("`kick` is not classified"));
    let new_request = compare(
        &names(&["login"]),
        &names(&["Lock", "Ban"]),
        &names(&["login", "Lock"]),
    );
    assert!(new_request[0].contains("`Ban`"));
    let stale = compare(
        &names(&["login"]),
        &names(&["Lock"]),
        &names(&["login", "Lock", "gone"]),
    );
    assert!(stale[0].contains("`gone`"));
    let twice = compare(
        &names(&["login"]),
        &names(&["Lock"]),
        &names(&["login", "Lock", "login"]),
    );
    assert!(twice[0].contains("listed twice"));
}
