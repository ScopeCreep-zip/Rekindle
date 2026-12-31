//! Friends, requests, invites and blocked people, and one friend's profile.

use rekindle_client::fmt::{abbreviate_key, format_timestamp, not_joinable};
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::{friend, IpcRequest};
use rekindle_types::dto::friends::{BlockedUser, Friend, OutgoingInvite, PendingRequest};
use rekindle_types::dto::infoview::InfoviewSubject;
use rekindle_types::dto::presence::GameTotalView;
use rekindle_types::friend::FriendshipState;
use rekindle_types::game_server::JoinSource;
use rekindle_types::presence::SessionStatus;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::target::Target;

use super::{ago, game_time, infoview, launch, read_address, Contents, Page};
use crate::input::action::Action;
use crate::overlay::picker::{Choice, Does};
use crate::shell::sidebar::presence;

pub(super) async fn people(client: &DaemonClient) -> Result<Contents, ClientError> {
    let mut friends: Vec<Friend> = client.ask(friend::List).await?;
    let requests: Vec<PendingRequest> = client.ask(friend::Requests).await?;
    let blocked: Vec<BlockedUser> = client.ask(friend::BlockedList).await?;
    let invites: Vec<OutgoingInvite> = client.ask(friend::InviteList).await?;
    let mut page = Contents::titled(Page::People.title());
    if !requests.is_empty() {
        page.heading("Requests");
    }
    for request in requests {
        let key = &request.public_key;
        let name = format!("{} ({})", request.display_name, abbreviate_key(key));
        let public_key = || key.clone();
        page.entry(
            &name,
            "wants to be friends",
            (!request.message.is_empty()).then(|| request.message.clone()),
            vec![
                Choice::ask(
                    "Accept",
                    IpcRequest::from(friend::Accept {
                        public_key: public_key(),
                    }),
                ),
                Choice::ask(
                    "Refuse",
                    IpcRequest::from(friend::Reject {
                        public_key: public_key(),
                    }),
                ),
                Choice::ask(
                    "Block",
                    IpcRequest::from(friend::Block {
                        public_key: public_key(),
                    }),
                ),
            ],
        );
    }
    friends.sort_by_key(|friend| {
        (
            presence(friend.status.as_wire_str()).0,
            friend.shown_name().to_lowercase(),
        )
    });
    page.heading("Friends");
    if friends.is_empty() {
        page.note("Nobody yet. Share a link, or use one from someone.");
    }
    for friend in &friends {
        let (_, mark) = presence(friend.status.as_wire_str());
        page.entry(
            friend.shown_name(),
            friend.status.as_wire_str(),
            friend_detail(client, friend),
            friend_choices(friend),
        );
        if let Some(row) = page.rows.last_mut() {
            row.mark = Some(mark);
        }
    }
    page.heading("Add and gather");
    for action in [Action::UseLink, Action::NewGroup, Action::ActiveProfile] {
        let text = if action == Action::ActiveProfile {
            "Share the friend link".to_owned()
        } else {
            crate::words::sentence(action.label())
        };
        page.action(&text, action, action.help());
    }
    if !blocked.is_empty() {
        page.heading("Blocked");
    }
    for user in blocked {
        let unblock = IpcRequest::from(friend::Unblock {
            public_key: user.public_key.clone(),
        });
        let name = format!(
            "{} ({})",
            user.display_name,
            abbreviate_key(&user.public_key)
        );
        page.entry(&name, "", None, vec![Choice::ask("Unblock", unblock)]);
    }
    if !invites.is_empty() {
        page.heading("Invites you made");
    }
    for invite in invites {
        page.entry(
            &abbreviate_key(&invite.invite_id),
            &invite.status,
            Some(format!(
                "until {}",
                format_timestamp(invite.expires_at.cast_unsigned())
            )),
            vec![
                Choice::new("Copy the link", Ok(Does::Copy(invite.url))),
                Choice::ask(
                    "Cancel it",
                    IpcRequest::from(friend::InviteCancel {
                        invite_id: invite.invite_id,
                    }),
                ),
            ],
        );
    }
    Ok(page)
}

/// What stands in the way first, then what they are doing.
fn friend_detail(client: &DaemonClient, friend: &Friend) -> Option<String> {
    if friend.identity_pin_mismatch {
        return Some("Their keys are not signed by the identity you know".to_owned());
    }
    if let Some(why) = &friend.handshake_error {
        return Some(format!("Secure session failed: {why}"));
    }
    if friend.handshake_retrying {
        return Some("Trying again with a fresh key".to_owned());
    }
    if friend.friendship_state == FriendshipState::PendingOut {
        return Some("Waiting for them to accept".to_owned());
    }
    if let Some(game) = &friend.game_info {
        return Some(format!("playing {}", game.game_name));
    }
    friend.status_message.clone().or_else(|| {
        let seen = friend.last_seen_at?;
        (friend.status == SessionStatus::Offline).then(|| format!("seen {}", ago(client, seen)))
    })
}

fn friend_choices(friend: &Friend) -> Vec<Choice> {
    let key = || friend.public_key.clone();
    let message = Target::try_from(&ConversationRef::dm(&friend.public_key))
        .map(|target| Does::Open(target, None))
        .map_err(|_| "Their key cannot be read".to_owned());
    vec![
        Choice::new("Message", message),
        Choice::new("Profile", Ok(Does::Show(Page::Friend(key())))),
        Choice::new("Join their game", join_friend(friend)),
        Choice::new("Copy their key", Ok(Does::Copy(key()))),
        Choice::ask(
            "Remove",
            IpcRequest::from(friend::Remove { public_key: key() }),
        ),
        Choice::ask(
            "Block",
            IpcRequest::from(friend::Block { public_key: key() }),
        ),
    ]
}

fn join_friend(friend: &Friend) -> Result<Does, String> {
    let game = friend.game_info.as_ref().ok_or("They are not in a game")?;
    if !game.joinable {
        return Err(game
            .joinable_reason
            .map_or("It cannot be joined", not_joinable)
            .to_owned());
    }
    let address = game.server_address.as_deref().ok_or("not on a server")?;
    Ok(launch(
        game.game_id,
        Some(read_address(address)?),
        JoinSource::FriendPresence,
    ))
}

pub(super) async fn friend(client: &DaemonClient, key: &str) -> Result<Contents, ClientError> {
    let friends: Vec<Friend> = client.ask(friend::List).await?;
    let subject = InfoviewSubject::Friend {
        public_key: key.to_owned(),
    };
    let view = infoview(client, subject).await?;
    let totals: Vec<GameTotalView> = client
        .ask_as(IpcRequest::FriendGameTotalsGet {
            public_key: key.to_owned(),
        })
        .await?;
    let friend = friends.iter().find(|friend| friend.public_key == key);
    let mut page = Contents::titled(friend.map_or("Profile", Friend::shown_name));
    if let Some(friend) = friend {
        page.heading("Friend");
        for choice in friend_choices(friend) {
            page.entry(
                &choice.label.clone(),
                "",
                choice.does.as_ref().err().cloned(),
                vec![choice],
            );
        }
        super::group::timer(&mut page, client, key).await;
    }
    page.infoview(&view);
    game_time(&mut page, client, &totals);
    Ok(page)
}
