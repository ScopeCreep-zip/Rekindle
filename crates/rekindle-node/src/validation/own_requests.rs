//! The fields of the requests about what is this identity's own: its
//! presence, its profile, its preferences and its games.

use rekindle_game_detect::{installed::SteamLayout, launcher, GameDatabase};
use rekindle_ipc::protocol::{
    GameRequest, PreferencesRequest, PresenceRequest, ProfileRequest, Refusal,
};
use rekindle_types::game_server::ServerAddress;
use rekindle_types::key_format::MAX_STATUS_LEN;
use rekindle_types::preferences::MediaDeviceChoice;
use rekindle_types::presence::{limits, SessionStatus};

use super::{name, opt, public_key, reject, text, Checked, MAX_ARCHIVE_LEN};

/// The longest id or label a capture or playback device goes by.
const MAX_DEVICE_ID: usize = 1024;

pub(super) fn presence(request: &PresenceRequest) -> Checked {
    match request {
        // Offline is the host's teardown's alone; "Appear Offline" is
        // Invisible, which peers cannot tell from it.
        PresenceRequest::Set(set) if set.status == SessionStatus::Offline => {
            Err(Refusal::with_remediation(
                400,
                "offline is set by locking or logging out",
                "pick invisible to appear offline",
            ))
        }
        PresenceRequest::Set(_) | PresenceRequest::Get(_) | PresenceRequest::GameClear(_) => Ok(()),
        PresenceRequest::SetMessage(set) if set.message.is_empty() => Ok(()),
        PresenceRequest::SetMessage(set) => text(&set.message, MAX_STATUS_LEN, "status message"),
        PresenceRequest::GameSet(set) => {
            name(&set.game_name, "game")?;
            opt(set.server_address.as_deref(), |address| {
                ServerAddress::parse(address)
                    .map(drop)
                    .map_err(|e| Refusal::new(400, format!("invalid server address: {e}")))
            })
        }
    }
}

pub(super) fn profile(request: &ProfileRequest) -> Checked {
    match request {
        ProfileRequest::SetNickname(set) => limits::display_name(&set.display_name)
            .map(drop)
            .map_err(|e| reject("display name", &e)),
        ProfileRequest::SetBio(set) => limits::bio(&set.bio)
            .map(drop)
            .map_err(|e| reject("bio", &e)),
        // The kind is a closed set; that the bytes are of it is
        // `rekindle-image`'s check, on decode.
        ProfileRequest::SetAvatar(set) => {
            if set.image.is_empty() || set.image.len() > MAX_ARCHIVE_LEN {
                return Err(Refusal::new(
                    400,
                    format!("invalid avatar: 1 to {MAX_ARCHIVE_LEN} bytes"),
                ));
            }
            Ok(())
        }
        ProfileRequest::BioGet(_) => Ok(()),
        ProfileRequest::FriendBioGet(get) => public_key(&get.public_key, "public key"),
        ProfileRequest::AvatarGet(get) => public_key(&get.public_key, "public key"),
    }
}

/// Auto-away's bound is its handler's, beside what stores it.
pub(super) fn preferences(request: &PreferencesRequest) -> Checked {
    match request {
        PreferencesRequest::SetMediaDevice(set) => media_device(&set.choice),
        PreferencesRequest::SetReadReceiptsEnabled(_)
        | PreferencesRequest::SetShareGameTotals(_)
        | PreferencesRequest::SetGameDetection(_)
        | PreferencesRequest::SetAutoAway(_)
        | PreferencesRequest::SetShareCurrentGame(_)
        | PreferencesRequest::SetKeepActivityLog(_)
        | PreferencesRequest::MediaDevicesGet(_) => Ok(()),
    }
}

fn media_device(choice: &MediaDeviceChoice) -> Checked {
    let given = match choice {
        MediaDeviceChoice::Input { id } | MediaDeviceChoice::Output { id } => [id.as_deref(), None],
        MediaDeviceChoice::Camera { id, label } => [id.as_deref(), label.as_deref()],
    };
    let bad = |id: &str| id.trim().is_empty() || id.len() > MAX_DEVICE_ID || id.contains('\0');
    if given.into_iter().flatten().any(bad) {
        return Err(Refusal::new(400, "invalid media device identifier"));
    }
    Ok(())
}

pub(super) fn game(request: &GameRequest) -> Checked {
    match request {
        GameRequest::TotalsGet(_) | GameRequest::HiddenGet(_) | GameRequest::InstalledGet(_) => {
            Ok(())
        }
        GameRequest::FriendTotalsGet(get) => public_key(&get.public_key, "public key"),
        GameRequest::Hide(hide) => game_id(hide.game_id),
        GameRequest::Unhide(unhide) => game_id(unhide.game_id),
        GameRequest::Launch(launch) => {
            if launch.server.is_some() != launch.source.names_server() {
                return Err(Refusal::new(
                    400,
                    "an installed launch takes no server; every other source one",
                ));
            }
            launcher::launch_target(
                GameDatabase::shared(),
                launch.game_id,
                launch.server.as_ref(),
                SteamLayout::CURRENT,
            )
            .map(drop)
            .map_err(|e| Refusal::new(400, format!("cannot launch: {e}")))
        }
        GameRequest::InviteSend(send) => {
            game_id(send.game_id)?;
            public_key(&send.public_key, "public key")
        }
    }
}

/// Game id 0 is "no database entry", never a game to hide, invite to or keep
/// a favourite server for.
pub(super) fn game_id(id: u32) -> Checked {
    if id == 0 {
        return Err(Refusal::new(400, "invalid game id: 0"));
    }
    Ok(())
}
