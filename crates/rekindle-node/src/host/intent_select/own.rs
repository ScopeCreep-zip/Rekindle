//! The review facts of the requests about what is this identity's own: its
//! presence, its profile, its preferences and its games.

use rekindle_idempotency::intent_gate::Selection;
use rekindle_ipc::protocol::{
    presence, GameRequest, IpcRequest, PreferencesRequest, PresenceRequest, ProfileRequest, Refusal,
};
use rekindle_types::intent::{IntentKind, Reversibility};

use super::{dm, game_launch, unlocked_identity};
use crate::daemon::dispatch::DaemonContext;

/// Complete `s` for `request`, one of these domains'. A read is no intent
/// (`COMMAND_TABLE`), so the gate never selects one.
pub(super) async fn selection(
    ctx: &DaemonContext,
    request: &IpcRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    match request {
        IpcRequest::Game(GameRequest::InviteSend(invite)) => {
            return dm::to_person(ctx, &invite.public_key, s).await;
        }
        IpcRequest::Game(GameRequest::Launch(launch)) => {
            let (game, server) = (launch.game_id, launch.server.as_ref());
            return game_launch::selection(ctx, game, server, launch.source, s).await;
        }
        _ => {}
    }
    s.subject = unlocked_identity(ctx);
    s.reversibility = match request {
        IpcRequest::Presence(_) | IpcRequest::Profile(ProfileRequest::SetNickname(_)) => {
            Reversibility::Undoable
        }
        // Friends already received it: setting another one reverses it.
        IpcRequest::Profile(ProfileRequest::SetBio(_)) => {
            Reversibility::ReversibleByInverse(IntentKind::SetBio)
        }
        // The old picture is not kept: another one replaces it.
        IpcRequest::Profile(ProfileRequest::SetAvatar(_)) => {
            Reversibility::ReversibleByInverse(IntentKind::SetAvatar)
        }
        IpcRequest::Preferences(request) => preference(request),
        IpcRequest::Game(GameRequest::Hide(_) | GameRequest::Unhide(_)) => {
            Reversibility::ReversibleByInverse(IntentKind::ShareCurrentGame)
        }
        _ => s.reversibility,
    };
    Ok(())
}

fn preference(request: &PreferencesRequest) -> Reversibility {
    let kind = match request {
        PreferencesRequest::SetReadReceiptsEnabled(_) => IntentKind::SetReadReceiptsEnabled,
        // What friends already received stays with them (plan E7.2).
        PreferencesRequest::SetShareGameTotals(_) => IntentKind::ShareGameTotals,
        // Friends already saw the game: turning it off stops showing it.
        PreferencesRequest::SetShareCurrentGame(_) => IntentKind::ShareCurrentGame,
        // Turning it off clears the feed, which nothing brings back.
        PreferencesRequest::SetKeepActivityLog(set) if !set.enabled => {
            return Reversibility::Never;
        }
        // Local only: setting it back reverses it.
        PreferencesRequest::SetKeepActivityLog(_)
        | PreferencesRequest::SetGameDetection(_)
        | PreferencesRequest::SetAutoAway(_)
        | PreferencesRequest::MediaDevicesGet(_)
        | PreferencesRequest::SetMediaDevice(_) => IntentKind::SetPreferences,
    };
    Reversibility::ReversibleByInverse(kind)
}

/// The request that puts back what `request` replaces of our presence.
pub(super) fn presence_before(
    ctx: &DaemonContext,
    request: &PresenceRequest,
) -> Option<IpcRequest> {
    let shown = ctx.own_presence.view();
    Some(match request {
        PresenceRequest::Set(_) => presence::Set {
            status: shown.status,
        }
        .into(),
        PresenceRequest::SetMessage(_) => presence::SetMessage {
            message: shown.status_message,
        }
        .into(),
        PresenceRequest::GameSet(_) | PresenceRequest::GameClear(_) => match shown.game {
            None => presence::GameClear.into(),
            Some(game) => presence::GameSet {
                game_name: game.game_name,
                game_id: (game.game_id != 0).then_some(game.game_id),
                elapsed_seconds: game.elapsed_seconds,
                server_address: game.server_address,
            }
            .into(),
        },
        PresenceRequest::Get(_) => return None,
    })
}
