//! Golden samples for what our own presence answers: the view, the game
//! totals and the hidden games.

use rekindle_types::dto::presence::{GameTotalView, HiddenGameView, OwnPresenceView};
use rekindle_types::presence::{IdleState, SessionStatus};
use serde_json::Value;

use super::{game, to};

pub(super) fn samples(add: &mut impl FnMut(&str, Value)) {
    add(
        "presence.view.playing",
        to(OwnPresenceView {
            status: SessionStatus::Busy,
            status_message: "fragging".into(),
            game: Some(game()),
            idle: IdleState::Active,
        }),
    );
    add(
        "presence.view.autoAway",
        to(OwnPresenceView {
            status: SessionStatus::Away,
            status_message: String::new(),
            game: None,
            idle: IdleState::AutoAway,
        }),
    );
    add(
        "presence.view.invisible",
        to(OwnPresenceView {
            status: SessionStatus::Invisible,
            status_message: String::new(),
            game: None,
            idle: IdleState::Unavailable,
        }),
    );
    add(
        "presence.gameTotals",
        to(vec![GameTotalView {
            game_id: 4181,
            game_name: "Counter-Strike 2".into(),
            icon_key: Some("xfire/8507".into()),
            total_secs: 9000,
            last_played: 1_700_000_000_000,
        }]),
    );
    add(
        "presence.hiddenGames",
        to(vec![HiddenGameView {
            game_id: 4181,
            game_name: "Counter-Strike 2".into(),
            icon_key: Some("xfire/8507".into()),
        }]),
    );
}
