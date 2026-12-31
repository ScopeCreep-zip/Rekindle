//! The rows of the pickers that go somewhere or run something.

use rekindle_types::attention::Rank;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::session::SessionId;
use rekindle_workspace::target::{TabKey, Target};

use crate::input::action::{Action, Group, Snapshot};
use crate::input::key::chord_label;
use crate::input::keymap::{Keymap, Table};
use crate::pane::list::{Item, Row};
use crate::shell::sidebar::channel_target;
use crate::store::Store;
use crate::text::Safe;

/// Every place there is: `recent` in its order, then what waits for the user,
/// the most pressing first, then the rest. So the first row is the place
/// before this one, and choosing it at once goes back.
#[must_use]
pub fn places(store: &Store, recent: &[Target], session: &SessionId) -> Vec<Row> {
    let mut all: Vec<(Target, Row)> = Vec::new();
    for community in store.communities.iter().flatten() {
        let name = Safe::line(&community.view.name);
        for channel in &community.view.channels {
            if let Some(target) = channel_target(&community.view.id, channel) {
                let title = Safe::line(&channel.name);
                all.push(row(target, '#', title.as_str(), name.as_str(), store));
            }
        }
        for thread in community.threads.values().filter(|thread| !thread.archived) {
            let of = ConversationRef::thread(&community.view.id, &thread.id);
            if let Ok(target) = Target::try_from(&of) {
                let title = Safe::line(&thread.name);
                all.push(row(target, '~', title.as_str(), name.as_str(), store));
            }
        }
    }
    for friend in store.friends.iter().flatten() {
        if let Ok(target) = Target::try_from(&ConversationRef::dm(&friend.public_key)) {
            let name = Safe::line(friend.shown_name());
            let kind = crate::words::asking::DIRECT_MESSAGE;
            all.push(row(target, '@', name.as_str(), kind, store));
        }
    }
    for group in store.groups.iter().flatten().filter(|group| !group.pending) {
        if let Ok(target) = Target::try_from(&ConversationRef::group(&group.group_id)) {
            let name = Safe::line(&group.name);
            let kind = crate::words::asking::A_GROUP;
            all.push(row(target, '@', name.as_str(), kind, store));
        }
    }
    all.sort_by_key(|(target, row)| {
        let nth = recent.iter().position(|held| held == target);
        let rank = row.unread.badge().map(|badge| badge.rank);
        let tier = match (nth, rank) {
            (Some(0), _) => 0,
            (_, Some(Rank::Mention)) => 1,
            (_, Some(Rank::Direct)) => 2,
            (Some(_), _) => 3,
            (None, Some(Rank::Message)) => 4,
            (None, None) => 5,
        };
        (tier, nth, row.text.to_lowercase())
    });
    let mut rows: Vec<Row> = all.into_iter().map(|(_, row)| row).collect();
    rows.extend(sessions(store, Some(session)));
    rows
}

fn row(target: Target, sign: char, name: &str, of: &str, store: &Store) -> (Target, Row) {
    let unread = target.conversation().map_or_default(|of| store.unread(&of));
    let row = Row {
        unread,
        right: of.to_owned(),
        ..Row::new(Item::Open(target.clone()), format!("{sign} {name}"))
    };
    (target, row)
}

/// The sessions, without `except`.
#[must_use]
pub fn sessions(store: &Store, except: Option<&SessionId>) -> Vec<Row> {
    store
        .sessions
        .iter()
        .filter(|session| !session.deleted && Some(&session.id) != except)
        .map(|session| Row {
            right: "session".to_owned(),
            ..Row::new(
                Item::Session(session.id.clone()),
                format!("! {}", session.name.as_str()),
            )
        })
        .collect()
}

/// The communities that have no tab in `open`.
#[must_use]
pub fn communities(store: &Store, open: &[TabKey]) -> Vec<Row> {
    store
        .communities
        .iter()
        .flatten()
        .filter(|community| {
            !open.iter().any(
                |tab| matches!(tab, TabKey::Community(key) if key.as_str() == community.view.id),
            )
        })
        .map(|community| {
            let name = Safe::line(&community.view.name);
            Row::new(Item::Community(community.view.id.clone()), name.as_str())
        })
        .collect()
}

/// Every action, with its key in `table`, by group. One that cannot run now
/// says why instead of what it does.
#[must_use]
pub fn actions(table: Table, keymap: &Keymap, state: &Snapshot) -> Vec<Row> {
    listed(Action::ALL, table, keymap, state)
}

/// What can be done with the message under the cursor.
#[must_use]
pub fn message(table: Table, keymap: &Keymap, state: &Snapshot) -> Vec<Row> {
    const ABOUT: &[Action] = &[
        Action::Reply,
        Action::OpenAnother,
        Action::React,
        Action::Edit,
        Action::Delete,
        Action::Copy,
        Action::OpenLink,
        Action::PinMessage,
        Action::Reveal,
        Action::Download,
        Action::Retry,
        Action::Discard,
        Action::MarkUnread,
        Action::MarkRead,
        Action::FollowThread,
        Action::Profile,
    ];
    listed(ABOUT, table, keymap, state)
}

fn listed(actions: &[Action], table: Table, keymap: &Keymap, state: &Snapshot) -> Vec<Row> {
    Group::ALL
        .into_iter()
        .flat_map(|group| {
            let rows: Vec<Row> = actions
                .iter()
                .filter(|action| action.group() == group)
                .map(|action| {
                    let refusal = action.refusal(state);
                    let binding = keymap.chord_for(table, *action, state);
                    // The menu has a key for most of what has none here.
                    let keys = binding
                        .map(|binding| chord_label(&binding.keys))
                        .or_else(|| {
                            let inner = keymap.chord_for(Table::Menu, *action, state)?;
                            let menu = keymap.chord_for(table, Action::Menu, state)?;
                            let keys = [menu.keys.as_slice(), inner.keys.as_slice()].concat();
                            Some(chord_label(&keys))
                        })
                        .unwrap_or_default();
                    let mine = binding.is_some_and(|binding| binding.chosen);
                    Row {
                        right: if mine {
                            format!("{keys} (yours)")
                        } else {
                            keys
                        },
                        detail: Some(refusal.unwrap_or(action.help()).to_owned()),
                        dim: refusal.is_some(),
                        ..Row::new(Item::Run(*action), crate::words::sentence(action.label()))
                    }
                })
                .collect();
            let heading = Row {
                heading: true,
                ..Row::note(group.label())
            };
            (!rows.is_empty())
                .then(|| std::iter::once(heading).chain(rows))
                .into_iter()
                .flatten()
        })
        .collect()
}
