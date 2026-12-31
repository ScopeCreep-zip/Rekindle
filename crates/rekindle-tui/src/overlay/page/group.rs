//! A group: who is in it, how long its messages stay, and coming and going.
//! The timer is a conversation's, so a friend's page has the same panel.
//! The Host names the members and says who may do what, and why not.

use rekindle_client::fmt::abbreviate_key;
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::{disappearing, friend, group_dm, identity, IpcRequest};
use rekindle_types::disappearing::duration_text;
use rekindle_types::dto::dm::DisappearingTimerView;
use rekindle_types::dto::friends::Friend;
use rekindle_types::dto::group_dm::GroupDmView;

use super::{Contents, Page};
use crate::overlay::picker::{Choice, Does};
use crate::overlay::prompt::Asking;
use crate::text::Safe;
use crate::words::sentence;

pub(super) async fn group(client: &DaemonClient, id: &str) -> Result<Contents, ClientError> {
    let groups: Vec<GroupDmView> = client.ask(group_dm::List).await?;
    let Some(group) = groups.into_iter().find(|group| group.group_id == id) else {
        let mut page = Contents::titled("Group");
        page.note("This profile is not in this group.");
        return Ok(page);
    };
    let friends: Vec<Friend> = client.ask(friend::List).await?;
    let own = client.ask(identity::Show).await?;
    let own = own.map_or_default(|own| own.public_key);
    let mut page = Contents::titled(Safe::line(&group.name).as_str());
    if group.pending {
        invited(&mut page, &group);
    }
    members(&mut page, &group, &friends, &own);
    if !group.pending {
        timer(&mut page, client, id).await;
        inviting(&mut page, &group, &friends);
        belonging(&mut page, &group);
    }
    Ok(page)
}

/// An invite is answered before anything else is.
fn invited(page: &mut Contents, group: &GroupDmView) {
    page.heading("Invite");
    let accept = group_dm::Accept {
        group_id: group.group_id.clone(),
    };
    page.operation(
        "Join the group",
        "Everyone in it sees that this profile joined.",
        None,
        Does::Ask(Box::new(IpcRequest::from(accept))),
    );
    let decline = group_dm::Decline {
        group_id: group.group_id.clone(),
    };
    page.operation(
        "Decline",
        "The group goes on without this profile.",
        None,
        Does::Ask(Box::new(IpcRequest::from(decline))),
    );
}

fn members(page: &mut Contents, group: &GroupDmView, friends: &[Friend], own: &str) {
    page.heading("Members");
    for member in &group.members {
        let key = &member.key;
        let choice = if key == own {
            Choice::new("View profile", Ok(Does::Show(Page::Profile)))
        } else if friends.iter().any(|friend| friend.public_key == *key) {
            Choice::new("View profile", Ok(Does::Show(Page::Friend(key.clone()))))
        } else {
            Choice::new("Copy public key", Ok(Does::Copy(key.clone())))
        };
        let does = choice.label.clone();
        page.entry(
            &member.label,
            &abbreviate_key(key),
            Some(does),
            vec![choice],
        );
    }
}

/// Every friend who is not in it. One the Host cannot add is shown with its
/// reason, never left out.
fn inviting(page: &mut Contents, group: &GroupDmView, friends: &[Friend]) {
    page.heading("Invite a friend");
    if let Some(why) = &group.invite_refused {
        page.note(why);
        return;
    }
    let is_member = |key: &str| group.members.iter().any(|member| member.key == key);
    let mut anyone = false;
    for friend in friends
        .iter()
        .filter(|friend| !is_member(&friend.public_key))
    {
        anyone = true;
        let invite = group_dm::Invite {
            group_id: group.group_id.clone(),
            members: vec![friend.public_key.clone()],
        };
        page.operation(
            friend.shown_name(),
            "They do not see earlier messages.",
            friend.group_dm_block.as_deref(),
            Does::Ask(Box::new(IpcRequest::from(invite))),
        );
    }
    if !anyone {
        page.note("Every friend is in this group.");
    }
}

fn belonging(page: &mut Contents, group: &GroupDmView) {
    page.heading("This group");
    page.operation(
        "Rename this group",
        "Everyone in it sees the new name.",
        group.rename_refused.as_deref(),
        Does::Prompt(Asking::RenameGroup(
            group.group_id.clone(),
            group.name.clone(),
        )),
    );
    let leave = group_dm::Leave {
        group_id: group.group_id.clone(),
    };
    page.operation(
        "Leave this group",
        "The others go on without this profile. An invite is needed to come back.",
        None,
        Does::Ask(Box::new(IpcRequest::from(leave))),
    );
}

/// How long the messages of `conversation` stay: a friend's key, or a
/// group's id. The rest of the page is worth having without it.
pub(super) async fn timer(page: &mut Contents, client: &DaemonClient, conversation: &str) {
    page.heading("Disappearing messages");
    let get = disappearing::Get {
        conversation: conversation.to_owned(),
    };
    match client.ask(get).await {
        Ok(view) => timers(page, conversation, &view),
        Err(error) => page.note(&format!("The timer is not here now: {error}")),
    }
}

fn timers(page: &mut Contents, conversation: &str, view: &DisappearingTimerView) {
    page.note(
        "New messages disappear this long after they are sent, or after they are read by who receives them. Everyone here sees a change. Copies already saved are not removed.",
    );
    for seconds in &view.presets {
        let set = disappearing::Set {
            conversation: conversation.to_owned(),
            seconds: *seconds,
        };
        page.option(
            &sentence(&duration_text(*seconds)),
            None,
            *seconds == view.seconds,
            IpcRequest::from(set),
        );
    }
    page.operation(
        "Another time",
        &format!(
            "Such as 90m or 1d 6h, at most {}.",
            duration_text(view.max_seconds)
        ),
        None,
        Does::Prompt(Asking::Timer(conversation.to_owned())),
    );
}

#[cfg(test)]
#[path = "group_tests.rs"]
mod tests;
