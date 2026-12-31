use super::*;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

/// Domain files (path, source), as the protocol's folders hold them.
fn files(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(path, src)| ((*path).to_string(), (*src).to_string()))
        .collect()
}

const COMMUNITY_MOD: &str = r"
    /// Declare it.
    macro_rules! community_domains { ($($domain:ident($request:ident)),+) => {}; }
    community_domains! {
        /// Who may stay.
        Members(MemberRequest),
        /// Pins (and search).
        Pins(PinRequest),
    }
";

const MEMBERS: &str = r#"
    request! { Kick { target: String }, "MemberKick", Write, Authenticated, None => () }
    request! { Bans, "BanList", Query, Authenticated, None => Vec<Ban> }
    domain! { MemberRequest in Community::Members { Kick, Bans } }
"#;

const PINS: &str = r#"
    request! {
        Pin { #[serde(with = "wire")] id: String },
        "MessagePin", Write, Authenticated, None => (),
        |pin| needs("this", &pin.id)
    }
    domain! { PinRequest in Community::Pins { Pin } }
"#;

const LOBBY: &str = r#"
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

const IPC: &str = "pub enum IpcRequest { Undo { id: String }, Community(CommunityRequest), \
                   Lobby(LobbyRequest), Subscribe }";

fn community() -> Vec<(String, String)> {
    files(&[
        ("community/mod.rs", COMMUNITY_MOD),
        ("community/members.rs", MEMBERS),
        ("community/pins.rs", PINS),
    ])
}

/// The community's files and a lobby file of `lobby`.
fn with_lobby(lobby: &str) -> Vec<(String, String)> {
    let mut all = community();
    all.extend(files(&[("lobby.rs", lobby)]));
    all
}

#[test]
fn the_three_sources_parse() {
    let invoke = "tauri::generate_handler![\n commands::auth::login,\n #[cfg(debug_assertions)]\n commands::auth::pqxdh_bundle_info,\n]";
    assert_eq!(
        tauri_commands(invoke),
        names(&["login", "pqxdh_bundle_info"])
    );
    assert_eq!(
        ipc_requests(IPC, &with_lobby(LOBBY)).unwrap(),
        names(&[
            "Undo",
            "MemberKick",
            "BanList",
            "MessagePin",
            "LobbyGet",
            "LobbyLeave",
            "Subscribe"
        ])
    );
    let table = r#"pub(crate) const CORE_ROWS: &[(&str, Option<IntentKind>)] = &[("login", Some(IntentKind::Login)), ("Lock", None)]; pub const COMMAND_TABLE: &[&[(&str, Option<IntentKind>)]] = &[CORE_ROWS];"#;
    assert_eq!(table_names(table).unwrap(), names(&["login", "Lock"]));
}

/// A variant that carries a type expands to that type's leaves, never to
/// its own name, and a type no file declares fails by name: one of the
/// community's too, so no community request passes unread.
#[test]
fn a_domain_expands_and_an_undeclared_one_fails() {
    let undeclared = ipc_requests(IPC, &community()).unwrap_err();
    assert!(undeclared.to_string().contains("LobbyRequest"));

    let mut no_pins = with_lobby(LOBBY);
    no_pins.retain(|(path, _)| path != "community/pins.rs");
    let undeclared = ipc_requests(IPC, &no_pins).unwrap_err();
    assert!(undeclared.to_string().contains("PinRequest"));

    let mut unlisted = with_lobby(LOBBY);
    unlisted.retain(|(path, _)| path != "community/mod.rs");
    let refused = ipc_requests(IPC, &unlisted).unwrap_err();
    assert!(refused.to_string().contains("no `community_domains!"));

    let no_community = "pub enum IpcRequest { Lobby(LobbyRequest), Lock }";
    let missing = ipc_requests(no_community, &with_lobby(LOBBY)).unwrap_err();
    assert!(missing.to_string().contains("no `IpcRequest::Community`"));
}

/// A request type gives the name its `request!` states; one its domain
/// lists and no `request!` declares fails by name.
#[test]
fn a_listed_request_without_a_stated_name_fails() {
    let listed = LOBBY.replace("{ Get, Leave }", "{ Get, Leave, Close }");
    let missing = ipc_requests(IPC, &with_lobby(&listed)).unwrap_err();
    assert!(missing.to_string().contains("`Close`"));

    // A request with fields of the Host's own, after the `;`, is named the
    // same way.
    let with_own = format!(
        "{listed}{}",
        r#"
        request! {
            /// Close it.
            Close { group_id: String; resolved: Option<Run> },
            "LobbyClose", Write, Authenticated, None => ()
        }
        "#
    );
    let leaves = ipc_requests(IPC, &with_lobby(&with_own)).unwrap();
    assert!(leaves.contains(&"LobbyClose".to_string()), "{leaves:?}");

    let outside = format!(
        "{listed}{}",
        r#"
        pub struct Close;
        impl Request for Close { const NAME: &'static str = "LobbyClose"; }
        request!(@facts Close, "LobbyClose", Write, Authenticated, None => ());
        "#
    );
    let refused = ipc_requests(IPC, &with_lobby(&outside)).unwrap_err();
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
