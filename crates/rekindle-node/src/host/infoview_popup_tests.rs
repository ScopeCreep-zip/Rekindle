//! The InfoView in a group conversation.

use rekindle_types::dto::infoview::{InfoviewSection, InfoviewSubject};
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
