//! `validate_request` against every rule it enforces.

use super::*;
use rekindle_ipc::protocol::{
    dm as direct, friend, ActivityRequest, ChannelMessageRequest, ChannelRequest, CommunityRequest,
    LifecycleRequest, MemberRequest, SettingsRequest,
};
use rekindle_types::key_format::{MAX_DESCRIPTION_LEN, MAX_NOTE_LEN};
use rekindle_types::member::MAX_TIMEOUT_SECONDS;
const B64: &str = "um7m8HxBluv6XceSaB3dK9Lq0ZpWtYv1NcRe4Gh7Jf2";
const HEX64: &str = "3f1a9c0b7e2d4f6a8b1c3e5d7f9a0b2c4d6e8f0a1b3c5d7e9f1a2b4c6d8e0f1a";
const HEX32: &str = "0123456789abcdef0123456789abcdef";

fn status_of(request: &IpcRequest) -> Option<u32> {
    match validate_request(request) {
        Ok(()) => None,
        Err(IpcResponse::Error { code, .. }) => Some(code),
        Err(other) => panic!("validation answered {other:?}"),
    }
}

fn rejected(request: &IpcRequest) -> bool {
    status_of(request) == Some(400)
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
fn community_refs_take_a_key_or_a_name() {
    for ok in [
        format!("VLD0:{B64}"),
        "My Community".into(),
        "日本語".into(),
    ] {
        assert!(!rejected(&IpcRequest::Community(
            CommunityRequest::Channels(ChannelRequest::ChannelList { community: ok })
        )));
    }
    for bad in [
        "VLD0:abc".to_owned(),
        String::new(),
        "   ".into(),
        "a\x1bb".into(),
        "a".repeat(MAX_NAME_LEN + 1),
    ] {
        assert!(rejected(&IpcRequest::Community(
            CommunityRequest::Channels(ChannelRequest::ChannelList { community: bad })
        )));
    }
}

#[test]
fn channel_send_checks_ref_and_body() {
    let send = |channel: &str, body: &str| {
        IpcRequest::Community(CommunityRequest::Messages(
            ChannelMessageRequest::ChannelSend {
                community: "c".into(),
                channel: channel.into(),
                body: body.into(),
                reply_to: None,
                draft: None,
            },
        ))
    };
    assert!(!rejected(&send(HEX32, "hello")));
    assert!(!rejected(&send("general", "hello")));
    assert!(rejected(&send("general", "")));
    assert!(rejected(&send("general", "  \n ")));
    assert!(rejected(&send(
        "general",
        &"a".repeat(rekindle_types::key_format::MAX_MESSAGE_LEN + 1)
    )));
    assert!(!rejected(&send(
        "general",
        &"é".repeat(rekindle_types::key_format::MAX_MESSAGE_LEN)
    )));
    assert!(rejected(&send("general", "bell\x07")));
    assert!(rejected(&send("", "hello")));
}

#[test]
fn pseudonyms_and_ids_are_exact_hex() {
    assert!(!rejected(&IpcRequest::Community(
        CommunityRequest::Members(MemberRequest::Kick {
            community: "c".into(),
            target_pseudonym: HEX64.into(),
            reason: None,
        })
    )));
    assert!(rejected(&IpcRequest::Community(CommunityRequest::Members(
        MemberRequest::Kick {
            community: "c".into(),
            target_pseudonym: "abcdef".into(),
            reason: None,
        }
    ))));
    assert!(!rejected(&IpcRequest::VoiceJoin {
        community: "c".into(),
        channel: HEX32.into(),
        muted: false,
        deafened: false
    }));
    assert!(rejected(&IpcRequest::VoiceJoin {
        community: "c".into(),
        channel: "general".into(),
        muted: false,
        deafened: false
    }));
    assert!(rejected(&IpcRequest::Community(
        CommunityRequest::Lifecycle(LifecycleRequest::InviteRevoke {
            community: "c".into(),
            invite_code: "raw-code".into()
        })
    )));
}

#[test]
fn key_scope_is_empty_or_a_channel_id() {
    let rotate = |channel: &str| {
        IpcRequest::Community(CommunityRequest::Messages(
            ChannelMessageRequest::MekRotate {
                community: "c".into(),
                channel: channel.into(),
            },
        ))
    };
    assert!(!rejected(&rotate("")));
    assert!(!rejected(&rotate(HEX32)));
    assert!(rejected(&rotate("general")));
}

#[test]
fn numeric_bounds() {
    let history = |limit| {
        IpcRequest::Community(CommunityRequest::Messages(
            ChannelMessageRequest::ChannelMessages {
                channel: "general".into(),
                limit,
                before: None,
            },
        ))
    };
    assert!(rejected(&history(0)));
    assert!(!rejected(&history(MAX_PAGE)));
    assert!(rejected(&history(MAX_PAGE + 1)));
    let timeout = |duration_seconds| {
        IpcRequest::Community(CommunityRequest::Members(MemberRequest::Timeout {
            community: "c".into(),
            target_pseudonym: HEX64.into(),
            duration_seconds,
            reason: None,
        }))
    };
    assert!(rejected(&timeout(0)));
    assert!(!rejected(&timeout(MAX_TIMEOUT_SECONDS)));
    assert!(rejected(&timeout(MAX_TIMEOUT_SECONDS + 1)));
    let create = |slowmode_seconds| {
        IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelCreate {
            community: "c".into(),
            name: "general".into(),
            kind: "text".into(),
            category: None,
            topic: Some("about\nthings".into()),
            slowmode_seconds,
            parent_voice_channel: None,
        }))
    };
    assert!(!rejected(&create(MAX_SLOWMODE_SECONDS)));
    assert!(rejected(&create(MAX_SLOWMODE_SECONDS + 1)));
}

#[test]
fn closed_vocabularies() {
    use rekindle_types::presence::SessionStatus;
    let presence = |status| IpcRequest::PresenceSet { status };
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
        IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelCreate {
            community: "c".into(),
            name: "general".into(),
            kind: kind.into(),
            category: None,
            topic: None,
            slowmode_seconds: 0,
            parent_voice_channel: None,
        }))
    };
    assert!(!rejected(&create("voice")));
    assert!(rejected(&create("chat")));
}

#[test]
fn status_and_description_caps() {
    let presence = |message: String| IpcRequest::PresenceSetMessage { message };
    assert!(!rejected(&presence("é".repeat(MAX_STATUS_LEN))));
    assert!(
        !rejected(&presence(String::new())),
        "an empty message clears it"
    );
    assert!(rejected(&presence("a".repeat(MAX_STATUS_LEN + 1))));
    let create = |description: String| {
        IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityCreate {
                name: "Rekindle".into(),
                description,
                approval_required: false,
                co_creators: Vec::new(),
            },
        ))
    };
    assert!(!rejected(&create("a".repeat(MAX_DESCRIPTION_LEN))));
    assert!(rejected(&create("a".repeat(MAX_DESCRIPTION_LEN + 1))));
}

fn message_of(request: &IpcRequest) -> String {
    match validate_request(request) {
        Err(IpcResponse::Error { message, .. }) => message,
        other => panic!("validation answered {other:?}"),
    }
}

/// The governance bounds come from `rekindle_governance::validate::bounds`
/// (plan E3.0), the error texts stay the boundary's own.
#[test]
fn governance_bounds_keep_their_error_texts() {
    let timeout = IpcRequest::Community(CommunityRequest::Members(MemberRequest::Timeout {
        community: "c".into(),
        target_pseudonym: HEX64.into(),
        duration_seconds: 0,
        reason: None,
    }));
    assert_eq!(
        message_of(&timeout),
        format!("timeout must be 1-{MAX_TIMEOUT_SECONDS} seconds, got 0")
    );
    let channel =
        IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelCreate {
            community: "c".into(),
            name: "general".into(),
            kind: "text".into(),
            category: None,
            topic: None,
            slowmode_seconds: MAX_SLOWMODE_SECONDS + 1,
            parent_voice_channel: None,
        }));
    assert_eq!(
        message_of(&channel),
        format!(
            "slowmode must be 0-{MAX_SLOWMODE_SECONDS} seconds, got {}",
            MAX_SLOWMODE_SECONDS + 1
        )
    );
    let community = IpcRequest::Community(CommunityRequest::Lifecycle(
        LifecycleRequest::CommunityCreate {
            name: "Rekindle".into(),
            description: "bell\u{7}".into(),
            approval_required: false,
            co_creators: Vec::new(),
        },
    ));
    assert!(message_of(&community).starts_with("invalid description: "));
}

/// An onboarding flow or welcome screen readers would drop is 400 at the
/// boundary, naming its field (plan E3.1 D3).
#[test]
fn onboarding_and_welcome_fields_are_bounded() {
    use rekindle_types::dto::onboarding::{
        GuideStepDto, OnboardingConfigEdit, WelcomeChannelEntryDto, WelcomeScreenDto,
    };
    use rekindle_types::governance::{
        MAX_ONBOARDING_GUIDE_STEPS, MAX_ONBOARDING_WELCOME_CHARS, MAX_WELCOME_SCREEN_CHANNELS,
    };
    let config = |config: OnboardingConfigEdit| {
        IpcRequest::Community(CommunityRequest::Settings(
            SettingsRequest::OnboardingConfigSet {
                community: "c".into(),
                config,
            },
        ))
    };
    let screen = |screen: WelcomeScreenDto| {
        IpcRequest::Community(CommunityRequest::Settings(
            SettingsRequest::WelcomeScreenSet {
                community: "c".into(),
                screen,
            },
        ))
    };
    let step = GuideStepDto {
        title: "Say hello".into(),
        description: "Introduce yourself".into(),
        channel_id: None,
        emoji: None,
    };
    let entry = WelcomeChannelEntryDto {
        channel_id: HEX32.into(),
        description: "Chat with everyone".into(),
        emoji: None,
    };
    assert_eq!(status_of(&config(OnboardingConfigEdit::default())), None);
    let long = config(OnboardingConfigEdit {
        welcome_message: Some("x".repeat(MAX_ONBOARDING_WELCOME_CHARS + 1)),
        ..OnboardingConfigEdit::default()
    });
    assert_eq!(message_of(&long), "welcome_message is out of bounds");
    let steps = config(OnboardingConfigEdit {
        guide_steps: vec![step; MAX_ONBOARDING_GUIDE_STEPS + 1],
        ..OnboardingConfigEdit::default()
    });
    assert!(rejected(&steps));
    assert_eq!(message_of(&steps), "guide_steps is out of bounds");
    let fits = screen(WelcomeScreenDto {
        description: "LAN party HQ".into(),
        channels: vec![entry.clone(); MAX_WELCOME_SCREEN_CHANNELS],
    });
    assert_eq!(status_of(&fits), None);
    let crowded = screen(WelcomeScreenDto {
        description: "LAN party HQ".into(),
        channels: vec![entry.clone(); MAX_WELCOME_SCREEN_CHANNELS + 1],
    });
    assert!(rejected(&crowded));
    assert_eq!(message_of(&crowded), "channels is out of bounds");
    let hidden = screen(WelcomeScreenDto {
        description: "LAN party HQ".into(),
        channels: vec![WelcomeChannelEntryDto {
            description: "bell\u{7}".into(),
            ..entry
        }],
    });
    assert_eq!(message_of(&hidden), "channel_description is out of bounds");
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
fn join_requires_a_full_invite_link() {
    assert!(rejected(&IpcRequest::Community(
        CommunityRequest::Lifecycle(LifecycleRequest::CommunityJoin {
            invite: format!("VLD0:{B64}")
        })
    )));
}

#[test]
fn agents() {
    assert!(!rejected(&IpcRequest::AgentRegister {
        name: "rekindle-tui".into(),
        agent_type: rekindle_ipc::message::AgentType::Bot,
        capabilities: vec!["chat:write".into()],
    }));
    assert!(rejected(&IpcRequest::AgentRegister {
        name: "bot".into(),
        agent_type: rekindle_ipc::message::AgentType::Bot,
        capabilities: vec!["chat".into()],
    }));
    assert!(rejected(&IpcRequest::AgentRevoke {
        name: "../escape".into()
    }));
    assert!(rejected(&IpcRequest::AgentRegister {
        name: "bot".into(),
        agent_type: rekindle_ipc::message::AgentType::Bot,
        capabilities: vec!["chat:write".into(), "chat:write".into()],
    }));
    assert!(rejected(&IpcRequest::AgentRegister {
        name: "bot".into(),
        agent_type: rekindle_ipc::message::AgentType::Bot,
        capabilities: vec!["has space".into()],
    }));
}

#[test]
fn profile_links_and_game_servers_are_checked() {
    assert!(!rejected(&IpcRequest::ProfileSetNickname {
        display_name: "Kali".into()
    }));
    assert!(rejected(&IpcRequest::ProfileSetNickname {
        display_name: "  ".into()
    }));
    assert!(rejected(&IpcRequest::ProfileSetAvatar {
        image: Vec::new(),
        kind: rekindle_types::image_kind::ImageKind::Png,
    }));
    assert!(!rejected(&IpcRequest::ProfileSetAvatar {
        image: vec![1, 2, 3],
        kind: rekindle_types::image_kind::ImageKind::Png,
    }));
    assert!(!rejected(&IpcRequest::LinkOpen {
        url: "https://example.com/a?b=c".into()
    }));
    for bad in [
        "http://example.com",
        "javascript:alert(1)",
        "file:///etc/passwd",
    ] {
        assert!(rejected(&IpcRequest::LinkOpen { url: bad.into() }), "{bad}");
    }
    let game = |server_address: &str| IpcRequest::GamePresenceSet {
        game_name: "Counter-Strike 2".into(),
        game_id: Some(4181),
        elapsed_seconds: 0,
        server_address: Some(server_address.into()),
    };
    assert!(!rejected(&game("1.2.3.4:27015")));
    assert!(rejected(&game("1.2.3.4:27015 +exec x")));
}

#[test]
fn game_server_requests_take_a_label_an_address_and_an_id() {
    let add = |label: &str, address: &str, game_id: &str| {
        IpcRequest::Community(CommunityRequest::Activities(
            ActivityRequest::GameServerAdd {
                community: "My Community".into(),
                game_id: game_id.into(),
                label: label.into(),
                address: address.into(),
            },
        ))
    };
    assert!(!rejected(&add("Friday CTF", "10.0.0.1:27015", "4100")));
    assert!(!rejected(&add("Friday CTF", "[::1]:27015", "4100")));
    assert!(rejected(&add(
        "Friday CTF",
        "steam://connect/1.2.3.4:1",
        "4100"
    )));
    assert!(rejected(&add(
        "Friday CTF",
        "1.2.3.4:27015 +exec x",
        "4100"
    )));
    assert!(rejected(&add("", "10.0.0.1:27015", "4100")));
    assert!(rejected(&add(&"l".repeat(101), "10.0.0.1:27015", "4100")));
    assert!(rejected(&add(
        "Friday CTF",
        "10.0.0.1:27015",
        &"9".repeat(65)
    )));
    let remove = |server_id: &str| {
        IpcRequest::Community(CommunityRequest::Activities(
            ActivityRequest::GameServerRemove {
                community: "My Community".into(),
                server_id: server_id.into(),
            },
        ))
    };
    assert!(!rejected(&remove("gs_0123456789abcdef")));
    assert!(rejected(&remove("gs_0123")));
    assert!(rejected(&remove("0123456789abcdef")));
    assert!(!rejected(&IpcRequest::Community(
        CommunityRequest::Activities(ActivityRequest::GameServerList {
            community: format!("VLD0:{B64}")
        })
    )));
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

/// Plan E3.4 Q1: a frontend reports at most 50 members on screen, each a
/// pseudonym; a longer report is refused, never cut.
#[test]
fn members_on_screen_are_capped_at_fifty_pseudonyms() {
    use rekindle_ipc::protocol::UnreadRequest;
    let report = |members: Vec<String>| {
        IpcRequest::Community(CommunityRequest::Unread(UnreadRequest::MembersOnScreen {
            community: "c".into(),
            members,
        }))
    };
    let keys = |n: usize| (0..n).map(|i| format!("{i:064x}")).collect::<Vec<_>>();
    assert!(!rejected(&report(keys(50))));
    assert!(!rejected(&report(Vec::new())));
    assert!(rejected(&report(keys(51))));
    assert!(rejected(&report(vec!["not hex".into()])));
}
