//! What a chat window's Info popup shows (Linux #83): a group chat's popup
//! the group, never our own page; a 1:1 chat's popup its friend without the
//! "Send Message" that would open the chat it is shown in.

use rekindle_types::dto::infoview::{InfoviewAction, InfoviewSection, InfoviewSubject};
use rekindle_types::dto::skin_run::SkinSelection;
use rekindle_types::group_dm::GroupDmRosterMember;

use super::infoview_tests::{ann_and_bob, get_selection};

/// A group chat's popup follows its `Group` selection to the group's page:
/// its name and members, no Activity, communities or friends in game.
#[tokio::test]
async fn a_group_chats_popup_shows_the_group_not_our_own_page() {
    let (_dirs, host, owner, bob) = ann_and_bob().await;
    let group_id = "cd".repeat(16);
    let member = |identity: &str, name: &str| GroupDmRosterMember {
        identity: identity.to_owned(),
        profile_record_key: "test-profile-record".into(),
        display_name: name.to_owned(),
        membership_generation: [1; 16],
    };
    let cara = "ca".repeat(32);
    let row = rekindle_db::repo::group_dms::GroupDmRow {
        group_id: group_id.clone(),
        name: "Raid Night".into(),
        roster: vec![
            member(&owner, "Ann"),
            member(&bob, "Bob"),
            member(&cara, "Cara"),
        ],
        epoch: 0,
        created_at: 1,
        origin_peer: None,
        favourite: false,
    };
    let me = owner.clone();
    host.ctx
        .require_db()
        .unwrap()
        .call(move |c| rekindle_db::repo::group_dms::insert(c, &me, &row))
        .await
        .unwrap();
    let chat = format!("chat-g{group_id}");
    let selection = SkinSelection::Group {
        group_id: group_id.clone(),
    };
    host.skin_window_opened(&chat, None, Some(selection));
    host.skin_window_opened("popup-chat-info", Some(&chat), None);
    let view = get_selection(&host, "popup-chat-info").await;
    assert_eq!(view.subject, InfoviewSubject::GroupDm { group_id });
    let [InfoviewSection::GroupDmMembers { name, members }] = view.sections.as_slice() else {
        panic!("{view:?}");
    };
    assert_eq!(name, "Raid Night");
    assert_eq!(
        members.iter().map(|m| &m.key).collect::<Vec<_>>(),
        [&owner, &bob, &cara]
    );
    assert_eq!(members[0].label, "You");
}

/// Bob's chat's popup shows Bob with "View Profile" only; the buddy list's
/// popup on Bob keeps "Send Message".
#[tokio::test]
async fn a_one_to_one_chats_popup_has_no_send_message() {
    let (_dirs, host, _owner, bob) = ann_and_bob().await;
    let friend = || SkinSelection::Friend {
        public_key: bob.clone(),
    };
    let actions = |view: &rekindle_types::dto::infoview::InfoviewView| match &view.sections[0] {
        InfoviewSection::FriendHeader { actions, .. } => actions.clone(),
        other => panic!("{other:?}"),
    };
    let chat = format!("chat-{}", rekindle_utils::text::prefix(&bob, 16));
    host.skin_window_opened(&chat, None, Some(friend()));
    host.skin_window_opened("popup-chat-info", Some(&chat), None);
    let in_chat = get_selection(&host, "popup-chat-info").await;
    assert_eq!(
        actions(&in_chat),
        [InfoviewAction::OpenProfile {
            public_key: bob.clone()
        }]
    );
    host.skin_window_opened("buddy-list", None, Some(friend()));
    host.skin_window_opened("popup-info", Some("buddy-list"), None);
    let apart = get_selection(&host, "popup-info").await;
    assert_eq!(
        actions(&apart),
        [
            InfoviewAction::OpenChat {
                public_key: bob.clone()
            },
            InfoviewAction::OpenProfile { public_key: bob }
        ]
    );
}
