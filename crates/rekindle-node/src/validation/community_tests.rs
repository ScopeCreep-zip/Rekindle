//! The community rules, through `validate_request`.

use rekindle_ipc::protocol::{
    community::activities, community::channels, community::lifecycle, community::members,
    community::messages, community::settings, voice, ActivityRequest, ChannelMessageRequest,
    ChannelRequest, CommunityRequest, IpcRequest, LifecycleRequest, MemberRequest, SettingsRequest,
};
use rekindle_types::channel::MAX_SLOWMODE_SECONDS;
use rekindle_types::key_format::MAX_NAME_LEN;
use rekindle_types::member::MAX_TIMEOUT_SECONDS;

use crate::validation::tests::{message_of, rejected, status_of, B64, HEX32, HEX64};
use crate::validation::MAX_PAGE;

#[test]
fn community_refs_take_a_key_or_a_name() {
    for ok in [
        format!("VLD0:{B64}"),
        "My Community".into(),
        "日本語".into(),
    ] {
        assert!(!rejected(&IpcRequest::Community(
            CommunityRequest::Channels(ChannelRequest::ChannelList(channels::ChannelList {
                community: ok
            }))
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
            CommunityRequest::Channels(ChannelRequest::ChannelList(channels::ChannelList {
                community: bad
            }))
        )));
    }
}

#[test]
fn channel_send_checks_ref_and_body() {
    let send = |channel: &str, body: &str| {
        IpcRequest::Community(CommunityRequest::Messages(
            ChannelMessageRequest::ChannelSend(messages::ChannelSend {
                community: "c".into(),
                channel: channel.into(),
                body: body.into(),
                reply_to: None,
                draft: None,
            }),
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
        CommunityRequest::Members(MemberRequest::Kick(members::Kick {
            community: "c".into(),
            target_pseudonym: HEX64.into(),
            reason: None,
        }))
    )));
    assert!(rejected(&IpcRequest::Community(CommunityRequest::Members(
        MemberRequest::Kick(members::Kick {
            community: "c".into(),
            target_pseudonym: "abcdef".into(),
            reason: None,
        })
    ))));
    assert!(!rejected(&IpcRequest::from(voice::Join {
        community: "c".into(),
        channel: HEX32.into(),
        muted: false,
        deafened: false
    })));
    assert!(rejected(&IpcRequest::from(voice::Join {
        community: "c".into(),
        channel: "general".into(),
        muted: false,
        deafened: false
    })));
    assert!(rejected(&IpcRequest::Community(
        CommunityRequest::Lifecycle(LifecycleRequest::InviteRevoke(lifecycle::InviteRevoke {
            community: "c".into(),
            invite_code: "raw-code".into()
        }))
    )));
}

#[test]
fn key_scope_is_empty_or_a_channel_id() {
    let rotate = |channel: &str| {
        IpcRequest::Community(CommunityRequest::Messages(
            ChannelMessageRequest::MekRotate(messages::MekRotate {
                community: "c".into(),
                channel: channel.into(),
            }),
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
            ChannelMessageRequest::ChannelMessages(messages::ChannelMessages {
                channel: "general".into(),
                limit,
                before: None,
            }),
        ))
    };
    assert!(rejected(&history(0)));
    assert!(!rejected(&history(MAX_PAGE)));
    assert!(rejected(&history(MAX_PAGE + 1)));
    let timeout = |duration_seconds| {
        IpcRequest::Community(CommunityRequest::Members(MemberRequest::Timeout(
            members::Timeout {
                community: "c".into(),
                target_pseudonym: HEX64.into(),
                duration_seconds,
                reason: None,
            },
        )))
    };
    assert!(rejected(&timeout(0)));
    assert!(!rejected(&timeout(MAX_TIMEOUT_SECONDS)));
    assert!(rejected(&timeout(MAX_TIMEOUT_SECONDS + 1)));
    let create = |slowmode_seconds| {
        IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelCreate(
            channels::ChannelCreate {
                community: "c".into(),
                name: "general".into(),
                kind: "text".into(),
                category: None,
                topic: Some("about\nthings".into()),
                slowmode_seconds,
                parent_voice_channel: None,
            },
        )))
    };
    assert!(!rejected(&create(MAX_SLOWMODE_SECONDS)));
    assert!(rejected(&create(MAX_SLOWMODE_SECONDS + 1)));
}

/// The governance bounds come from `rekindle_governance::validate::bounds`
/// (plan E3.0), the error texts stay the boundary's own.
#[test]
fn governance_bounds_keep_their_error_texts() {
    let timeout = IpcRequest::Community(CommunityRequest::Members(MemberRequest::Timeout(
        members::Timeout {
            community: "c".into(),
            target_pseudonym: HEX64.into(),
            duration_seconds: 0,
            reason: None,
        },
    )));
    assert_eq!(
        message_of(&timeout),
        format!("timeout must be 1-{MAX_TIMEOUT_SECONDS} seconds, got 0")
    );
    let channel = IpcRequest::Community(CommunityRequest::Channels(ChannelRequest::ChannelCreate(
        channels::ChannelCreate {
            community: "c".into(),
            name: "general".into(),
            kind: "text".into(),
            category: None,
            topic: None,
            slowmode_seconds: MAX_SLOWMODE_SECONDS + 1,
            parent_voice_channel: None,
        },
    )));
    assert_eq!(
        message_of(&channel),
        format!(
            "slowmode must be 0-{MAX_SLOWMODE_SECONDS} seconds, got {}",
            MAX_SLOWMODE_SECONDS + 1
        )
    );
    let community = IpcRequest::Community(CommunityRequest::Lifecycle(
        LifecycleRequest::CommunityCreate(lifecycle::CommunityCreate {
            name: "Rekindle".into(),
            description: "bell\u{7}".into(),
            approval_required: false,
            co_creators: Vec::new(),
        }),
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
            SettingsRequest::OnboardingConfigSet(settings::OnboardingConfigSet {
                community: "c".into(),
                config,
            }),
        ))
    };
    let screen = |screen: WelcomeScreenDto| {
        IpcRequest::Community(CommunityRequest::Settings(
            SettingsRequest::WelcomeScreenSet(settings::WelcomeScreenSet {
                community: "c".into(),
                screen,
            }),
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
fn join_requires_a_full_invite_link() {
    assert!(rejected(&IpcRequest::Community(
        CommunityRequest::Lifecycle(LifecycleRequest::CommunityJoin(lifecycle::CommunityJoin {
            invite: format!("VLD0:{B64}"),
            display_name: None
        }))
    )));
}

#[test]
fn game_server_requests_take_a_label_an_address_and_an_id() {
    let add = |label: &str, address: &str, game_id: &str| {
        IpcRequest::Community(CommunityRequest::Activities(
            ActivityRequest::GameServerAdd(activities::GameServerAdd {
                community: "My Community".into(),
                game_id: game_id.into(),
                label: label.into(),
                address: address.into(),
            }),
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
            ActivityRequest::GameServerRemove(activities::GameServerRemove {
                community: "My Community".into(),
                server_id: server_id.into(),
            }),
        ))
    };
    assert!(!rejected(&remove("gs_0123456789abcdef")));
    assert!(rejected(&remove("gs_0123")));
    assert!(rejected(&remove("0123456789abcdef")));
    assert!(!rejected(&IpcRequest::Community(
        CommunityRequest::Activities(ActivityRequest::GameServerList(
            activities::GameServerList {
                community: format!("VLD0:{B64}")
            }
        ))
    )));
}

/// Plan E3.4 Q1: a frontend reports at most 50 members on screen, each a
/// pseudonym; a longer report is refused, never cut.
#[test]
fn members_on_screen_are_capped_at_fifty_pseudonyms() {
    use rekindle_ipc::protocol::{community::unread, UnreadRequest};
    let report = |members: Vec<String>| {
        IpcRequest::Community(CommunityRequest::Unread(UnreadRequest::MembersOnScreen(
            unread::MembersOnScreen {
                community: "c".into(),
                members,
            },
        )))
    };
    let keys = |n: usize| (0..n).map(|i| format!("{i:064x}")).collect::<Vec<_>>();
    assert!(!rejected(&report(keys(50))));
    assert!(!rejected(&report(Vec::new())));
    assert!(rejected(&report(keys(51))));
    assert!(rejected(&report(vec!["not hex".into()])));
}
