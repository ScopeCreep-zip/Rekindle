//! `validate_request` against the rules that are not one domain's: keys,
//! names, identities, friends, presence, agents and links. A domain's own
//! rules are tested beside it (`community_tests.rs`, `pins_tests.rs`, ...).

use super::*;
use rekindle_ipc::protocol::{
    community::channels, community::lifecycle, dm as direct, friend, host, presence, profile,
    ChannelRequest, CommunityRequest, LifecycleRequest,
};
use rekindle_types::key_format::{MAX_DESCRIPTION_LEN, MAX_NOTE_LEN, MAX_STATUS_LEN};

pub(super) const B64: &str = "um7m8HxBluv6XceSaB3dK9Lq0ZpWtYv1NcRe4Gh7Jf2";
pub(super) const HEX64: &str = "3f1a9c0b7e2d4f6a8b1c3e5d7f9a0b2c4d6e8f0a1b3c5d7e9f1a2b4c6d8e0f1a";
pub(super) const HEX32: &str = "0123456789abcdef0123456789abcdef";

pub(super) fn status_of(request: &IpcRequest) -> Option<u32> {
    validate_request(request).err().map(|refused| refused.code)
}

pub(super) fn rejected(request: &IpcRequest) -> bool {
    status_of(request) == Some(400)
}

pub(super) fn message_of(request: &IpcRequest) -> String {
    validate_request(request)
        .expect_err("validation refuses it")
        .message
}

#[test]
fn short_and_multibyte_keys_are_400_not_a_panic() {
    for key in ["abc", "", "é", &"é".repeat(32), &HEX64.to_uppercase()] {
        assert!(rejected(&IpcRequest::from(friend::Remove {
            public_key: key.to_owned()
        })));
        assert!(rejected(&IpcRequest::from(direct::Typing {
            peer_key: key.to_owned(),
            typing: true
        })));
    }
    assert_eq!(
        status_of(&IpcRequest::from(friend::Remove {
            public_key: HEX64.to_owned()
        })),
        None
    );
}

#[test]
fn friend_add_needs_a_friend_code_and_a_bounded_note() {
    let add =
        |code: String, message: String| IpcRequest::from(friend::AddFromCode { code, message });
    let code = format!(
        "rekindle://add/{}/VLD0:{}/{}",
        "ab".repeat(32),
        "a".repeat(43),
        rekindle_test_fixtures::FRIEND_TOKEN
    );
    assert!(!rejected(&add(code.clone(), "hi\nthere".into())));
    assert!(rejected(&add("ab".repeat(32), String::new())));
    assert!(rejected(&add(code, "a".repeat(MAX_NOTE_LEN + 1))));
}

#[test]
fn a_friend_invite_is_bounded_before_it_is_decoded() {
    let invite = |invite: String| IpcRequest::from(friend::AddFromInvite { invite });
    assert!(!rejected(&invite("rekindle://abc".into())));
    assert!(rejected(&invite(String::new())));
    assert!(rejected(&invite(
        "a".repeat(rekindle_types::invite::MAX_FRIEND_INVITE_URL_LEN + 1)
    )));
}

#[test]
fn closed_vocabularies() {
    use rekindle_types::presence::SessionStatus;
    let presence = |status| IpcRequest::from(presence::Set { status });
    for ok in [
        SessionStatus::Online,
        SessionStatus::Away,
        SessionStatus::Busy,
        SessionStatus::Invisible,
    ] {
        assert!(!rejected(&presence(ok)));
    }
    assert!(
        rejected(&presence(SessionStatus::Offline)),
        "only the teardown writes offline"
    );
    let create = |kind: &str| {
        IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelCreate(
            channels::ChannelCreate {
                community: "c".into(),
                name: "general".into(),
                kind: kind.into(),
                category: None,
                topic: None,
                slowmode_seconds: 0,
                parent_voice_channel: None,
            },
        )))
    };
    assert!(!rejected(&create("voice")));
    assert!(rejected(&create("chat")));
}

#[test]
fn status_and_description_caps() {
    let presence = |message: String| IpcRequest::from(presence::SetMessage { message });
    assert!(!rejected(&presence("é".repeat(MAX_STATUS_LEN))));
    assert!(
        !rejected(&presence(String::new())),
        "an empty message clears it"
    );
    assert!(rejected(&presence("a".repeat(MAX_STATUS_LEN + 1))));
    let create = |description: String| {
        IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityCreate(lifecycle::CommunityCreate {
                name: "Rekindle".into(),
                description,
                approval_required: false,
                co_creators: Vec::new(),
            }),
        ))
    };
    assert!(!rejected(&create("a".repeat(MAX_DESCRIPTION_LEN))));
    assert!(rejected(&create("a".repeat(MAX_DESCRIPTION_LEN + 1))));
}

#[test]
fn deletes_name_a_key_and_typed_proofs_are_bounded() {
    assert!(!rejected(&IpcRequest::from(
        rekindle_ipc::protocol::identity::Delete {
            identity: "ab".repeat(32)
        }
    )));
    assert!(rejected(&IpcRequest::from(
        rekindle_ipc::protocol::identity::Delete {
            identity: "../x".into()
        }
    )));
    let commit = |name: String| IpcRequest::IntentCommit {
        intent_id: rekindle_types::intent::IntentId::v7(1_000, [7; 10]),
        proof: rekindle_types::intent::IntentProof::Typed(name),
    };
    assert!(!rejected(&commit("general".into())));
    assert!(rejected(&commit("a".repeat(MAX_NAME_LEN + 1))));
}

#[test]
fn display_names() {
    let create = |name: &str| {
        IpcRequest::from(rekindle_ipc::protocol::identity::Create {
            display_name: Some(name.into()),
            passphrase: rekindle_test_fixtures::PASSPHRASE.into(),
        })
    };
    assert!(!rejected(&create("  alice  ")));
    assert!(!rejected(&create(&"日".repeat(
        rekindle_types::presence::limits::MAX_DISPLAY_NAME_LEN
    ))));
    assert!(rejected(&create(&"a".repeat(
        rekindle_types::presence::limits::MAX_DISPLAY_NAME_LEN + 1
    ))));
    assert!(rejected(&create("")));
    assert!(rejected(&create("   ")));
    assert!(!rejected(&IpcRequest::from(
        rekindle_ipc::protocol::identity::Create {
            display_name: None,
            passphrase: rekindle_test_fixtures::PASSPHRASE.into(),
        }
    )));
    assert!(rejected(&create("hello\x00world")));
}

#[test]
fn identity_requests_name_a_key_and_a_new_passphrase_is_not_empty() {
    assert!(rejected(&IpcRequest::from(
        rekindle_ipc::protocol::identity::Unlock {
            identity: "not a key".into(),
            proof: rekindle_types::unlock::UnlockProof::Passphrase("p".into()),
        }
    )));
    assert!(!rejected(&IpcRequest::from(
        rekindle_ipc::protocol::identity::Unlock {
            identity: "ab".repeat(32),
            proof: rekindle_types::unlock::UnlockProof::Passphrase(
                rekindle_types::passphrase::Passphrase::default()
            ),
        }
    )));
    assert!(rejected(&IpcRequest::from(
        rekindle_ipc::protocol::identity::Create {
            display_name: Some("Alice".into()),
            passphrase: rekindle_types::passphrase::Passphrase::default(),
        }
    )));
    assert!(rejected(&IpcRequest::from(
        rekindle_ipc::protocol::identity::Import {
            archive: String::new(),
            passphrase: "p".into(),
        }
    )));
}

#[test]
fn agents() {
    assert!(!rejected(&IpcRequest::from(host::AgentRegister {
        public_key: HEX64.into(),
        name: "rekindle-tui".into(),
        agent_type: rekindle_ipc::message::AgentType::Bot,
        capabilities: vec!["chat:write".into()],
    })));
    assert!(rejected(&IpcRequest::from(host::AgentRegister {
        public_key: HEX64.into(),
        name: "bot".into(),
        agent_type: rekindle_ipc::message::AgentType::Bot,
        capabilities: vec!["chat".into()],
    })));
    assert!(rejected(&IpcRequest::from(host::AgentRevoke {
        name: "../escape".into()
    })));
    assert!(rejected(&IpcRequest::from(host::AgentRegister {
        public_key: HEX64.into(),
        name: "bot".into(),
        agent_type: rekindle_ipc::message::AgentType::Bot,
        capabilities: vec!["chat:write".into(), "chat:write".into()],
    })));
    assert!(rejected(&IpcRequest::from(host::AgentRegister {
        public_key: HEX64.into(),
        name: "bot".into(),
        agent_type: rekindle_ipc::message::AgentType::Bot,
        capabilities: vec!["has space".into()],
    })));
}

#[test]
fn profile_links_and_game_servers_are_checked() {
    assert!(!rejected(&IpcRequest::from(profile::SetNickname {
        display_name: "Kali".into()
    })));
    assert!(rejected(&IpcRequest::from(profile::SetNickname {
        display_name: "  ".into()
    })));
    assert!(rejected(&IpcRequest::from(profile::SetAvatar {
        image: Vec::new(),
        kind: rekindle_types::image_kind::ImageKind::Png,
    })));
    assert!(!rejected(&IpcRequest::from(profile::SetAvatar {
        image: vec![1, 2, 3],
        kind: rekindle_types::image_kind::ImageKind::Png,
    })));
    assert!(!rejected(&IpcRequest::from(host::LinkOpen {
        url: "https://example.com/a?b=c".into()
    })));
    for bad in [
        "http://example.com",
        "javascript:alert(1)",
        "file:///etc/passwd",
    ] {
        assert!(
            rejected(&IpcRequest::from(host::LinkOpen { url: bad.into() })),
            "{bad}"
        );
    }
    let game = |server_address: &str| {
        IpcRequest::from(presence::GameSet {
            game_name: "Counter-Strike 2".into(),
            game_id: Some(4181),
            elapsed_seconds: 0,
            server_address: Some(server_address.into()),
        })
    };
    assert!(!rejected(&game("1.2.3.4:27015")));
    assert!(rejected(&game("1.2.3.4:27015 +exec x")));
}

/// Plan E7.1: a quick-wipe arming carries a duress passphrase and a panic
/// shortcut shaped as `app_settings.panic_shortcut`'s CHECK allows.
#[test]
fn a_quick_wipe_arming_is_shaped() {
    let arm = |pass: &str, shortcut: Option<&str>| {
        IpcRequest::from(rekindle_ipc::protocol::quick_wipe::Arm {
            duress_passphrase: pass.into(),
            shortcut: shortcut.map(str::to_string),
        })
    };
    assert_eq!(status_of(&arm("duress", None)), None);
    assert_eq!(
        status_of(&arm("duress", Some("CommandOrControl+Shift+F12"))),
        None
    );
    assert_eq!(status_of(&arm("", None)), Some(400));
    for bad in ["F12", "Ctrl+", "+X", "Ctrl+Shift+F12; rm", &"A+".repeat(40)] {
        assert_eq!(status_of(&arm("duress", Some(bad))), Some(400), "{bad}");
    }
}
