use rekindle_ipc::protocol::{disappearing, group_dm, IpcRequest};
use rekindle_types::dto::dm::DisappearingTimerView;
use rekindle_types::dto::friends::Friend;
use rekindle_types::dto::group_dm::{GroupDmView, GroupDmViewMember};
use rekindle_types::friend::{FriendState, FriendshipState};

use super::{belonging, inviting, members, timers};
use crate::overlay::page::{Contents, Page};
use crate::overlay::picker::{Choice, Does};
use crate::overlay::prompt::Asking;
use crate::pane::list::{Item, Row};
use crate::tokens::Glyph;

fn group() -> GroupDmView {
    let member = |key: &str, label: &str| GroupDmViewMember {
        key: key.repeat(32),
        label: label.to_owned(),
    };
    GroupDmView {
        group_id: "ab".repeat(16),
        name: "Climbing".to_owned(),
        members: vec![member("01", "Ann"), member("02", "Bob")],
        epoch: 1,
        pending: false,
        origin_peer: None,
        favourite: false,
        rename_refused: None,
        invite_refused: None,
        call_refused: None,
    }
}

fn row<'a>(page: &'a Contents, text: &str) -> &'a Row {
    page.rows
        .iter()
        .find(|row| row.text == text)
        .unwrap_or_else(|| panic!("no row {text:?}"))
}

/// The one thing choosing the row of this text does.
fn choice<'a>(page: &'a Contents, text: &str) -> &'a Choice {
    let Some(Item::Entry(at)) = &row(page, text).item else {
        panic!("{text:?} does nothing")
    };
    let [choice] = page.choices[*at].as_slice() else {
        panic!("{text:?} does more than one thing")
    };
    choice
}

#[test]
fn the_timer_in_force_is_marked_even_when_it_is_no_preset() {
    for (seconds, label) in [(0, "Off"), (3_600, "1 hour"), (5_400, "1 hour 30 minutes")] {
        let mut page = Contents::titled("Bob");
        timers(&mut page, "bob", &DisappearingTimerView::of(seconds));
        let marked: Vec<&str> = page
            .rows
            .iter()
            .filter(|row| row.mark == Some(Glyph::Selected))
            .map(|row| row.text.as_str())
            .collect();
        assert_eq!(marked, [label]);
    }
}

#[test]
fn choosing_a_timer_asks_for_that_one_in_that_conversation() {
    let mut page = Contents::titled("Bob");
    timers(&mut page, "bob", &DisappearingTimerView::of(0));
    let Ok(Does::Ask(request)) = &choice(&page, "8 hours").does else {
        panic!("it asks the Host")
    };
    let IpcRequest::Disappearing(disappearing::DisappearingRequest::Set(set)) = &**request else {
        panic!("it sets the timer: {request:?}")
    };
    assert_eq!((set.conversation.as_str(), set.seconds), ("bob", 28_800));
    assert!(matches!(
        &choice(&page, "Another time").does,
        Ok(Does::Prompt(Asking::Timer(of))) if of == "bob"
    ));
}

fn friend(key: &str, name: &str) -> Friend {
    let state = FriendState::new(key.repeat(32), name.to_owned(), FriendshipState::Accepted);
    Friend::of(&state)
}

/// Whoever has a page is gone to; of anyone else there is only the key.
#[test]
fn a_member_leads_to_the_page_there_is_of_them() {
    let group = group();
    let own = &group.members[0].key;
    let mut page = Contents::titled("Climbing");
    members(&mut page, &group, &[], own);
    assert!(matches!(
        choice(&page, "Ann").does,
        Ok(Does::Show(Page::Profile))
    ));
    assert!(matches!(choice(&page, "Bob").does, Ok(Does::Copy(_))));

    let mut page = Contents::titled("Climbing");
    members(&mut page, &group, &[friend("02", "Bob")], own);
    assert!(matches!(
        choice(&page, "Bob").does,
        Ok(Does::Show(Page::Friend(_)))
    ));
}

/// A friend the Host cannot add yet is there with its reason, and one who
/// is in the group is not offered.
#[test]
fn a_friend_who_cannot_be_added_says_why() {
    let blocked = friend("03", "Cat");
    let why = blocked.group_dm_block.clone().expect("no profile is held");
    let mut page = Contents::titled("Climbing");
    inviting(&mut page, &group(), &[friend("02", "Bob"), blocked]);
    assert!(!page.rows.iter().any(|row| row.text == "Bob"));
    assert!(row(&page, "Cat").dim);
    assert_eq!(choice(&page, "Cat").does.as_ref().err(), Some(&why));
}

/// The Host decides, and its words are what is read.
#[test]
fn what_the_host_refuses_says_why_and_leaving_stays() {
    let refused = GroupDmView {
        rename_refused: Some("only its creator renames it".to_owned()),
        invite_refused: Some("the group is full".to_owned()),
        ..group()
    };
    let mut page = Contents::titled("Climbing");
    inviting(&mut page, &refused, &[]);
    belonging(&mut page, &refused);
    assert!(page.rows.iter().any(|row| row.text == "the group is full"));
    let rename = row(&page, "Rename this group");
    assert!(rename.dim);
    assert_eq!(
        choice(&page, "Rename this group").does.as_ref().err(),
        Some(&"only its creator renames it".to_owned())
    );
    let Ok(Does::Ask(request)) = &choice(&page, "Leave this group").does else {
        panic!("leaving asks the Host")
    };
    assert!(matches!(
        &**request,
        IpcRequest::GroupDm(group_dm::GroupDmRequest::Leave(_))
    ));
}

#[test]
fn renaming_begins_with_the_name_it_has() {
    let mut page = Contents::titled("Climbing");
    belonging(&mut page, &group());
    assert!(matches!(
        &choice(&page, "Rename this group").does,
        Ok(Does::Prompt(Asking::RenameGroup(_, name))) if name == "Climbing"
    ));
}
