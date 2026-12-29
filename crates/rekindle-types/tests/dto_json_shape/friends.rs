//! Golden samples for the friend DTOs (plan E2.1).

use rekindle_types::dto::friends::{
    BlockedUser, Friend, FriendCodeView, InviteCreated, OutgoingInvite, PendingRequest,
    SafetyNumberView,
};
use rekindle_types::friend::{FriendState, FriendshipState, GameInfoState, NotJoinableReason};
use rekindle_types::presence::SessionStatus;
use serde_json::Value;

use super::{pk, to};

pub(super) fn samples(add: &mut impl FnMut(&str, Value)) {
    let mut accepted = FriendState::new(pk('b'), "Bob".into(), FriendshipState::Accepted);
    accepted.nickname = Some("Bobby".into());
    accepted.status = SessionStatus::Busy;
    accepted.status_message = Some("raiding".into());
    accepted.group_id = Some(7);
    accepted.group = Some("Raid team".into());
    accepted.identity_pin_mismatch = true;
    accepted.last_seen_at = Some(1_700_000_000_000);
    accepted.game_info = Some(GameInfoState {
        game_id: 4181,
        game_name: "Counter-Strike 2".into(),
        server_info: None,
        elapsed_seconds: 90,
        server_address: Some("10.0.0.1:27015".into()),
        icon_key: Some("xfire/8507".into()),
        joinable: true,
        joinable_reason: None,
    });
    add("friends.friend.accepted", to(Friend::of(&accepted)));
    add(
        "friends.gameInfo.cannotLaunch",
        to(GameInfoState {
            game_id: 4300,
            game_name: "Minecraft".into(),
            server_info: None,
            elapsed_seconds: 30,
            server_address: Some("10.0.0.1:25565".into()),
            icon_key: Some("xfire/6216".into()),
            joinable: false,
            joinable_reason: Some(NotJoinableReason::CannotLaunch),
        }),
    );
    let mut pending = FriendState::new(pk('c'), "Cy".into(), FriendshipState::PendingOut);
    pending.status = SessionStatus::Online;
    pending.handshake_error = Some("their accept carried no session data".into());
    add("friends.friend.pendingOut", to(Friend::of(&pending)));
    add(
        "friends.pendingRequest",
        to(PendingRequest {
            public_key: pk('d'),
            display_name: "Dee".into(),
            message: "remember me from LAN night?".into(),
            received_at: 1_700_000_000_000,
        }),
    );
    add(
        "friends.blockedUser",
        to(BlockedUser {
            public_key: pk('e'),
            display_name: "Eve".into(),
            blocked_at: 1_700_000_000_000,
        }),
    );
    add(
        "friends.outgoingInvite",
        to(OutgoingInvite {
            invite_id: "3f2a7c1e-0000-4000-8000-000000000001".into(),
            url: "rekindle://abc".into(),
            created_at: 1_700_000_000_000,
            expires_at: 1_700_172_800_000,
            status: "responded".into(),
            accepted_by: Some(pk('f')),
        }),
    );
    add(
        "friends.inviteCreated",
        to(InviteCreated {
            url: "rekindle://abc".into(),
            invite_id: "3f2a7c1e-0000-4000-8000-000000000001".into(),
            created_at: 1_700_000_000_000,
            expires_at: 1_700_604_800_000,
        }),
    );
    add(
        "friends.friendCode",
        to(FriendCodeView {
            url: format!(
                "rekindle://add/{}/VLD0:abc/{}",
                pk('a'),
                rekindle_test_fixtures::FRIEND_TOKEN
            ),
            public_key: pk('a'),
            profile_key: "VLD0:abc".into(),
            token: rekindle_test_fixtures::FRIEND_TOKEN.into(),
            qr_rows: vec!["101".into(), "010".into(), "101".into()],
        }),
    );
    add(
        "friends.safetyNumber",
        to(SafetyNumberView {
            peer_key: pk('b'),
            digits: "123456789012345678901234567890123456789012345678901234567890".into(),
            scannable: vec![0x08, 0x02],
            qr_rows: vec!["101".into(), "010".into(), "101".into()],
            verified: false,
            verified_at: None,
            changed: true,
        }),
    );
}
