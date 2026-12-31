//! Our own presence, profile, game, settings and audit log: one request each to the
//! host, which owns them (plan E1.1).

use rekindle_ipc::protocol::{
    community::settings, game, host, preferences, presence, profile, servers, CommunityRequest,
    IpcRequest, ServersRequest, SettingsRequest,
};
use rekindle_types::preferences::MediaDeviceChoice;
use rekindle_types::presence::{PresencePolicyField, SessionStatus};
use rekindle_types::subscription_events::{
    EventCategory, GameActivity, PresenceEvent, SubscriptionEvent, SubscriptionFilter,
};
use rekindle_utils::text::sanitize_for_display;

use crate::cli::{AuditCmd, GameCmd, PresenceCmd, PresenceStatus, ProfileCmd, SettingsCmd, Switch};
use crate::helpers;
use crate::output::format;
use crate::output::OutputMode;
use rekindle_client::fmt::abbreviate_key;
use rekindle_client::DaemonClient;

pub async fn dispatch(
    cmd: &PresenceCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let own = match cmd {
        PresenceCmd::Set { status } => {
            let status = match status {
                PresenceStatus::Online => SessionStatus::Online,
                PresenceStatus::Away => SessionStatus::Away,
                PresenceStatus::Busy => SessionStatus::Busy,
                PresenceStatus::Invisible => SessionStatus::Invisible,
            };
            helpers::ask(client, presence::Set { status }).await?
        }
        PresenceCmd::Message { text } => {
            let message = text.clone();
            helpers::ask(client, presence::SetMessage { message }).await?
        }
        PresenceCmd::Show => helpers::ask(client, presence::Get).await?,
        PresenceCmd::Watch { community } => return watch(client, community.as_deref(), mode).await,
    };
    format::print_structured(&own, mode)
}

/// `presence watch`: friends' presence as it changes, and with `community`
/// its members' too, until Ctrl-C.
async fn watch(
    client: &DaemonClient,
    community: Option<&str>,
    mode: OutputMode,
) -> anyhow::Result<()> {
    // Events name a community by its anchor key; the user may give a name.
    let anchor = match community {
        Some(community) => Some(crate::community_ref::anchor(client, community).await?),
        None => None,
    };
    let filter = SubscriptionFilter::categories(vec![EventCategory::Presence]);
    crate::watch::stream(client, vec![filter], mode, |event| {
        presence_line(event, anchor.as_deref())
    })
    .await
}

/// The line a presence change is shown as; `None` for one not watched: our
/// own, and a member of any community but `anchor`.
fn presence_line(event: &SubscriptionEvent, anchor: Option<&str>) -> Option<String> {
    let SubscriptionEvent::Presence(event) = event else {
        return None;
    };
    let (who, snapshot) = match event {
        PresenceEvent::FriendChanged {
            peer_key, snapshot, ..
        } => (peer_key, snapshot),
        PresenceEvent::CommunityMemberChanged {
            community,
            pseudonym,
            snapshot,
        } if anchor == Some(community.as_str()) => (pseudonym, snapshot),
        PresenceEvent::CommunityMemberChanged { .. }
        | PresenceEvent::SelfChanged { .. }
        | PresenceEvent::SelfProfileChanged { .. } => return None,
    };
    let game = snapshot.game.as_ref().map(|game| match game {
        GameActivity::Idle => "playing nothing".to_owned(),
        GameActivity::Playing { game_name, .. } => {
            format!("playing {}", sanitize_for_display(game_name))
        }
    });
    let said = snapshot
        .status_message
        .as_deref()
        .map(sanitize_for_display)
        .filter(|message| !message.is_empty());
    // What the change did not observe is not told as if it were.
    let seen: Vec<String> = [snapshot.status.clone(), said, game]
        .into_iter()
        .flatten()
        .collect();
    (!seen.is_empty()).then(|| format!("{}: {}", abbreviate_key(who), seen.join(", ")))
}

pub async fn dispatch_profile(
    cmd: &ProfileCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    match cmd {
        ProfileCmd::Nickname { name } => {
            let display_name = name.clone();
            helpers::ask_and_print(client, profile::SetNickname { display_name }, mode).await
        }
        ProfileCmd::Avatar { file } => {
            let (image, kind) = helpers::read_picture(file)?;
            helpers::ask_and_print(client, profile::SetAvatar { image, kind }, mode).await
        }
    }
}

pub async fn dispatch_settings(
    cmd: &SettingsCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let value = helpers::send(client, settings_request(cmd)).await?;
    format::print_structured(&value, mode)
}

pub(crate) fn settings_request(cmd: &SettingsCmd) -> IpcRequest {
    let edit = |community: &String, field| {
        IpcRequest::Community(CommunityRequest::Settings(
            SettingsRequest::CommunitySetPresencePolicyField(
                settings::CommunitySetPresencePolicyField {
                    community: community.clone(),
                    field,
                },
            ),
        ))
    };
    let device = |choice| IpcRequest::from(preferences::SetMediaDevice { choice });
    let on = |state: &Switch| matches!(state, Switch::On);
    match cmd {
        SettingsCmd::MediaDevices => preferences::MediaDevicesGet.into(),
        SettingsCmd::InputDevice { id } => device(MediaDeviceChoice::Input { id: id.clone() }),
        SettingsCmd::OutputDevice { id } => device(MediaDeviceChoice::Output { id: id.clone() }),
        SettingsCmd::Camera { label } => device(MediaDeviceChoice::Camera {
            id: None,
            label: label.clone(),
        }),
        SettingsCmd::ReadReceipts { state } => {
            preferences::SetReadReceiptsEnabled { enabled: on(state) }.into()
        }
        SettingsCmd::GameTotals { state } => {
            preferences::SetShareGameTotals { enabled: on(state) }.into()
        }
        SettingsCmd::GameDetection { state } => {
            preferences::SetGameDetection { enabled: on(state) }.into()
        }
        SettingsCmd::AutoAway { minutes } => preferences::SetAutoAway { minutes: *minutes }.into(),
        SettingsCmd::ShareGame { state } => {
            preferences::SetShareCurrentGame { enabled: on(state) }.into()
        }
        SettingsCmd::ShareLocation {
            community,
            state: Some(state),
        } => edit(
            community,
            PresencePolicyField::ShareLocation(state.members()),
        ),
        SettingsCmd::ShareLocation {
            community,
            state: None,
        } => IpcRequest::Community(CommunityRequest::Settings(
            SettingsRequest::CommunityGetPresencePolicy(settings::CommunityGetPresencePolicy {
                community: community.clone(),
            }),
        )),
        SettingsCmd::PresencePolicy { community, field } => edit(community, field.into()),
        SettingsCmd::ActivityLog { state } => {
            preferences::SetKeepActivityLog { enabled: on(state) }.into()
        }
    }
}

pub async fn dispatch_game(
    cmd: &GameCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let value = helpers::send(client, game_request(cmd)).await?;
    format::print_structured(&value, mode)
}

/// The host request one `game` subcommand sends.
pub fn game_request(cmd: &GameCmd) -> IpcRequest {
    match cmd {
        GameCmd::Set { name, id, server } => presence::GameSet {
            game_name: name.clone(),
            game_id: *id,
            elapsed_seconds: 0,
            server_address: server.clone(),
        }
        .into(),
        GameCmd::Clear => presence::GameClear.into(),
        GameCmd::Hidden => game::HiddenGet.into(),
        GameCmd::Hide { id } => game::Hide { game_id: *id }.into(),
        GameCmd::Unhide { id } => game::Unhide { game_id: *id }.into(),
        GameCmd::Favourites => {
            IpcRequest::Servers(ServersRequest::FavouritesGet(servers::FavouritesGet))
        }
        GameCmd::Servers => IpcRequest::Servers(ServersRequest::View(servers::View)),
        GameCmd::RecentRemove { id, server } => {
            IpcRequest::Servers(ServersRequest::RecentRemove(servers::RecentRemove {
                game_id: *id,
                server: server.clone(),
            }))
        }
        GameCmd::FavouriteAdd { id, server, label } => {
            IpcRequest::Servers(ServersRequest::FavouriteAdd(servers::FavouriteAdd {
                game_id: *id,
                server: server.clone(),
                label: label.clone(),
            }))
        }
        GameCmd::FavouriteRemove { id, server } => {
            IpcRequest::Servers(ServersRequest::FavouriteRemove(servers::FavouriteRemove {
                game_id: *id,
                server: server.clone(),
            }))
        }
        GameCmd::Invite { friend, id, server } => game::InviteSend {
            public_key: friend.clone(),
            game_id: *id,
            server: server.clone(),
        }
        .into(),
        GameCmd::Installed => game::InstalledGet.into(),
        GameCmd::Launch { id, server, source } => game::Launch {
            game_id: *id,
            server: server.clone(),
            source: (*source).into(),
        }
        .into(),
    }
}

pub async fn dispatch_audit(
    cmd: &AuditCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let request = match cmd {
        AuditCmd::Verify => IpcRequest::from(host::AuditVerify),
        AuditCmd::Export { since, path } => IpcRequest::from(host::AuditExport {
            since: *since,
            path: std::path::absolute(path)?
                .into_os_string()
                .into_string()
                .map_err(|_| anyhow::anyhow!("the export path is not UTF-8"))?,
        }),
    };
    let value = helpers::send(client, request).await?;
    format::print_structured(&value, mode)
}

/// `undo <id>`: the inverse the host offered.
pub async fn undo(id: &str, client: &DaemonClient, mode: OutputMode) -> anyhow::Result<()> {
    let id: rekindle_types::intent::IntentId =
        serde_json::from_value(serde_json::Value::String(id.to_owned()))
            .map_err(|e| anyhow::anyhow!("not an undo id: {e}"))?;
    let value = helpers::send(client, IpcRequest::Undo { id }).await?;
    format::print_structured(&value, mode)
}

#[cfg(test)]
#[path = "presence_tests.rs"]
mod tests;
