use std::collections::BTreeSet;

use rekindle_types::intent::{kind_of, IntentClass, IntentId, IntentOutcome};
use rekindle_types::subscription_events::{FriendEvent, NetworkEvent, SubscriptionEvent};

use super::{action, actions, events, named, request, shape, ApiError, Shape, API_VERSION};
use crate::protocol::{presence, IpcRequest, PresenceRequest};

/// The Host's gate refuses a request without a row in the intent table, and
/// a name that two requests share could reach only one of them.
#[test]
fn every_request_is_an_action_with_a_name_of_its_own_and_a_row() {
    let mut names = BTreeSet::new();
    for action in actions() {
        let name = &action.name;
        assert!(names.insert(name), "{name} is there twice");
        assert!(kind_of(action.request).is_some(), "{name} has no row");
        assert!(
            !matches!(shape(&action.path), Shape::Other | Shape::Domain(_)),
            "{name} is no request"
        );
        let parts: Vec<&str> = name.split('.').collect();
        assert_eq!(parts.len(), 2, "{name} is what it is about and does");
        assert!(parts.iter().all(|part| !part.is_empty()), "{name}");
    }
}

/// An event is told under a name that a script can ask for.
#[test]
fn an_event_is_named_as_it_is_listed() {
    let peer = "ab".repeat(32);
    let accepted = SubscriptionEvent::Friend(FriendEvent::Accepted {
        peer_key: peer.clone(),
        display_name: None,
    });
    let (name, fields) = named(&accepted).expect("JSON");
    assert_eq!(name, "friend.accepted");
    assert_eq!(fields["peerKey"], peer);
    let settled = SubscriptionEvent::IntentSettled {
        hold_id: IntentId(uuid::Uuid::from_u128(7)),
        outcome: IntentOutcome::Declined,
    };
    let (name, fields) = named(&settled).expect("JSON");
    assert_eq!(name, "intent_settled");
    assert_eq!(fields["outcome"], "declined");
    let resumed = SubscriptionEvent::Network(NetworkEvent::RouteResumed {});
    let held = SubscriptionEvent::HeldReviews(Vec::new());
    for event in [accepted, settled, resumed, held] {
        let (name, _) = named(&event).expect("JSON");
        assert!(events().contains(&name), "{name} is not listed");
    }
    let distinct: BTreeSet<_> = events().iter().collect();
    assert_eq!(distinct.len(), events().len());
}

/// What version 1 promised is pinned: its actions, what each takes and how
/// deliberate it is, and its events. `UPDATE_GOLDEN=1` rewrites the file, which is right for
/// something added; what goes or changes its meaning raises [`API_VERSION`].
#[test]
fn the_contract_is_what_was_promised() {
    let mut contract = String::new();
    for action in actions() {
        let class = action
            .class
            .map_or_else(|| "no intent".to_owned(), |class| format!("{class:?}"));
        let fields = action.fields.join(" ");
        contract.push_str(format!("{} [{class}] {fields}", action.name).trim_end());
        contract.push('\n');
    }
    for event in events() {
        contract.push_str("event ");
        contract.push_str(event);
        contract.push('\n');
    }
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/golden/api_v{API_VERSION}.txt"));
    if std::env::var_os("UPDATE_GOLDEN").is_some_and(|update| update == "1") {
        std::fs::write(&path, contract).expect("write the contract");
        return;
    }
    let promised = std::fs::read_to_string(&path).expect("the contract of this version");
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<BTreeSet<_>>();
    let (promised, now) = (lines(&promised), lines(&contract));
    let gone: Vec<_> = promised.difference(&now).collect();
    let new: Vec<_> = now.difference(&promised).collect();
    assert!(
        gone.is_empty() && new.is_empty(),
        "gone or changed: {gone:#?}\nnew: {new:#?}"
    );
}

/// The names of typed requests come from beside their variants. Each has to
/// be the name of the request its path leads to.
#[test]
fn an_action_without_fields_is_the_request_it_names() {
    let mut read = 0;
    for action in actions().iter().filter(|action| action.fields.is_empty()) {
        let request = request(&action.name, None).expect(&action.name);
        assert_eq!(request.name(), action.request);
        read += 1;
    }
    assert!(read > 0, "none was read");
}

#[test]
fn a_name_says_what_it_is_about_and_what_it_does() {
    for (name, asks) in [
        ("dm.send", "DmSend"),
        ("group_dm.send", "GroupDmSend"),
        ("session.list", "WorkspaceList"),
        ("community.members", "CommunityMembers"),
        ("community.kick", "Kick"),
        ("identity.lock", "Lock"),
        ("node.status", "Status"),
        ("host.network_status", "NetworkStatus"),
    ] {
        assert_eq!(action(name).map(|action| action.request), Ok(asks));
    }
}

#[test]
fn fields_reach_the_request() {
    let input = Some(r#"{"message":"back at three"}"#);
    assert!(matches!(
        request("presence.set_message", input),
        Ok(IpcRequest::Presence(PresenceRequest::SetMessage(presence::SetMessage { message }))) if message == "back at three"
    ));
}

#[test]
fn an_action_says_how_deliberate_it_is() {
    let class = |name| action(name).expect("an action").class;
    assert_eq!(class("friend.list"), None);
    assert_eq!(class("identity.export"), Some(IntentClass::Protected));
}

#[test]
fn an_input_that_does_not_fit_is_refused_without_repeating_it() {
    for unknown in ["host.nothing", "host.subscribe", "DmSend", "dm", ""] {
        assert_eq!(request(unknown, None).err(), Some(ApiError::UnknownAction));
    }
    let extra = Some(r#"{"message":"a","colour":"b"}"#);
    assert!(matches!(
        request("presence.set_message", extra).err(),
        Some(ApiError::UnknownField {
            takes: ["message"],
            ..
        })
    ));
    let to_nothing = Some(r#"{"message":"a"}"#);
    assert!(matches!(
        request("presence.get", to_nothing).err(),
        Some(ApiError::UnknownField { takes: [], .. })
    ));
    assert!(matches!(
        request("presence.set_message", None).err(),
        Some(ApiError::Input { absent, .. }) if absent == ["message"]
    ));
    // Serde's own words would quote the value.
    let wrong = Some(r#"{"minutes":"hunter2"}"#);
    let refused = request("preferences.set_auto_away", wrong).err();
    let said = refused.expect("not a number").to_string();
    assert!(!said.contains("hunter2"), "{said}");
    for not_an_object in ["", "[1]", "{} {}", "\"a\""] {
        assert!(
            request("presence.get", Some(not_an_object)).is_err(),
            "{not_an_object:?}"
        );
    }
}
