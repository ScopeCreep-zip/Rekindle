//! Input validation for the daemon security boundary.
//!
//! [`validate_request`] checks every string and bounded number of an
//! [`IpcRequest`] once, in the host's gate (`host/gate.rs`) for every
//! frontend, before any handler runs: handlers receive only well-formed
//! input. The match is exhaustive, so a
//! new variant cannot reach a handler unvalidated. The CLI may also
//! validate for UX; the daemon enforces.

use rekindle_governance::validate::bounds;
use rekindle_types::channel::MAX_SLOWMODE_SECONDS;
use rekindle_types::key_format::{
    self, KeyFormatError, MAX_NAME_LEN, MAX_STATUS_LEN, MAX_TOPIC_LEN,
};

use rekindle_ipc::noise_keys::validate_agent_name;
use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest, IpcResponse, ServersRequest};

/// Largest identity archive (base64) an import takes: the bus's whole
/// application frame (`framing::MAX_APP_FRAME`, 16 MiB).
const MAX_ARCHIVE_LEN: usize = rekindle_ipc::framing::MAX_APP_FRAME as usize;

/// Largest page a history or inbox query returns: Discord's message-list
/// `limit` (1-100).
const MAX_PAGE: u32 = 100;

type Checked = Result<(), IpcResponse>;

/// Map a `key_format` rejection to the 400 the IPC caller sees.
fn reject(label: &str, e: &KeyFormatError) -> IpcResponse {
    IpcResponse::error(400, format!("invalid {label}: {e}"))
}

fn public_key(s: &str, label: &str) -> Checked {
    key_format::public_key_hex(s)
        .map(drop)
        .map_err(|e| reject(label, &e))
}

fn pseudonym(s: &str, label: &str) -> Checked {
    key_format::pseudonym_hex(s)
        .map(drop)
        .map_err(|e| reject(label, &e))
}

fn hex16(s: &str, label: &str) -> Checked {
    key_format::hex16_id(s)
        .map(drop)
        .map_err(|e| reject(label, &e))
}

fn community(s: &str) -> Checked {
    key_format::community_ref(s)
        .map(drop)
        .map_err(|e| reject("community", &e))
}

fn channel(s: &str) -> Checked {
    key_format::channel_ref(s)
        .map(drop)
        .map_err(|e| reject("channel", &e))
}

fn name(s: &str, label: &str) -> Checked {
    key_format::name(s, MAX_NAME_LEN)
        .map(drop)
        .map_err(|e| reject(&format!("{label} name"), &e))
}

fn text(s: &str, max: usize, label: &str) -> Checked {
    key_format::text(s, max)
        .map(drop)
        .map_err(|e| reject(label, &e))
}

/// A message body: the shared rule (not blank, bounded, no format
/// characters), as a received one meets too.
fn message_body(body: &str) -> Checked {
    key_format::message_body(body)
        .map(drop)
        .map_err(|e| reject("message body", &e))
}

fn opt<T: ?Sized>(value: Option<&T>, check: impl FnOnce(&T) -> Checked) -> Checked {
    value.map_or(Ok(()), check)
}

/// A key scope on the wire: a channel's 32-hex id, or empty for the
/// community key.
fn key_scope(s: &str) -> Checked {
    if s.is_empty() {
        return Ok(());
    }
    hex16(s, "channel id")
}

fn page(limit: u32) -> Checked {
    if (1..=MAX_PAGE).contains(&limit) {
        Ok(())
    } else {
        Err(IpcResponse::error(
            400,
            format!("limit must be 1-{MAX_PAGE}, got {limit}"),
        ))
    }
}

/// A slowmode interval: the bound every governance reader applies
/// ([`bounds::slowmode_ok`]).
fn slowmode(seconds: u32) -> Checked {
    if bounds::slowmode_ok(seconds) {
        Ok(())
    } else {
        Err(IpcResponse::error(
            400,
            format!("slowmode must be 0-{MAX_SLOWMODE_SECONDS} seconds, got {seconds}"),
        ))
    }
}

/// A commit's proof: a typed name within the longest name a subject has.
/// A passphrase is opaque.
fn proof(proof: &rekindle_types::intent::IntentProof) -> Checked {
    match proof {
        rekindle_types::intent::IntentProof::Typed(name) => text(name, MAX_NAME_LEN, "typed name"),
        rekindle_types::intent::IntentProof::Commit
        | rekindle_types::intent::IntentProof::Acknowledged
        | rekindle_types::intent::IntentProof::Passphrase(_) => Ok(()),
    }
}

/// A status a user may pick: Offline is the host's teardown's alone;
/// "Appear Offline" is Invisible, which peers cannot tell from it.
fn presence_status(status: rekindle_types::presence::SessionStatus) -> Checked {
    if status == rekindle_types::presence::SessionStatus::Offline {
        return Err(IpcResponse::error_with_remediation(
            400,
            "offline is set by locking or logging out",
            "pick invisible to appear offline",
        ));
    }
    Ok(())
}

/// An avatar image: not empty, within the bus's frame.
fn avatar(image: &[u8]) -> Checked {
    if image.is_empty() || image.len() > MAX_ARCHIVE_LEN {
        return Err(IpcResponse::error(
            400,
            format!("invalid avatar: 1 to {MAX_ARCHIVE_LEN} bytes"),
        ));
    }
    Ok(())
}

/// Validate a channel kind string.
fn channel_kind(kind: &str) -> Checked {
    match kind {
        "text" | "voice" | "announcement" | "forum" | "stage" | "directory" | "media"
        | "events" => Ok(()),
        other => Err(IpcResponse::error(
            400,
            format!(
                "invalid channel kind '{other}' — expected: text, voice, announcement, \
                 forum, stage, directory, media, events"
            ),
        )),
    }
}

fn agent_name(name: &str) -> Checked {
    validate_agent_name(name)
        .map_err(|e| IpcResponse::error(400, format!("invalid agent name: {e}")))
}

/// Each capability is one of the closed vocabulary
/// (`AgentCapability`), declared once.
fn capabilities(capabilities: &[String]) -> Checked {
    let mut seen = std::collections::HashSet::new();
    for capability in capabilities {
        let Some(parsed) = rekindle_ipc::protocol::AgentCapability::parse(capability) else {
            return Err(IpcResponse::error(
                400,
                format!("unknown capability '{capability}'"),
            ));
        };
        if !seen.insert(parsed) {
            return Err(IpcResponse::error(
                400,
                format!("capability '{capability}' declared twice"),
            ));
        }
    }
    Ok(())
}

/// A new identity's display name, and a passphrase that is not empty.
/// A new identity: a name, when given, is a valid display name (a blank one
/// is refused, not taken for none); the passphrase is not empty.
fn new_identity(display_name: Option<&str>, passphrase: &str) -> Checked {
    if let Some(name) = display_name {
        rekindle_types::presence::limits::display_name(name)
            .map_err(|e| reject("display name", &e))?;
    }
    if passphrase.is_empty() {
        return Err(IpcResponse::error(400, "invalid passphrase: empty"));
    }
    Ok(())
}

/// A quick-wipe arming (plan E7.1): a duress passphrase, and a panic
/// shortcut shaped as `app_settings.panic_shortcut`'s CHECK allows
/// (`Modifier+Key`, letters, digits and `+`, 3 to 64 characters).
fn quick_wipe_arm(duress_passphrase: &str, shortcut: Option<&str>) -> Checked {
    if duress_passphrase.is_empty() {
        return Err(IpcResponse::error(400, "invalid duress passphrase: empty"));
    }
    if let Some(s) = shortcut {
        let shaped = (3..=64).contains(&s.len())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '+')
            && s.split('+').count() >= 2
            && s.split('+').all(|part| !part.is_empty());
        if !shaped {
            return Err(IpcResponse::error(
                400,
                "invalid panic shortcut: Modifier+Key, letters and digits",
            ));
        }
    }
    Ok(())
}

/// An identity archive (base64) within the bus's frame.
fn identity_archive(archive: &str) -> Checked {
    if archive.is_empty() || archive.len() > MAX_ARCHIVE_LEN {
        return Err(IpcResponse::error(
            400,
            format!("invalid archive: 1 to {MAX_ARCHIVE_LEN} base64 characters"),
        ));
    }
    Ok(())
}

/// Our own presence, profile and links.
fn own(request: &IpcRequest) -> Checked {
    match request {
        IpcRequest::PresenceSet { status } => presence_status(*status),
        IpcRequest::PresenceSetMessage { message } => {
            if message.is_empty() {
                return Ok(());
            }
            text(message, MAX_STATUS_LEN, "status message")
        }
        IpcRequest::ProfileSetBio { bio } => rekindle_types::presence::limits::bio(bio)
            .map(drop)
            .map_err(|e| reject("bio", &e)),
        IpcRequest::ProfileSetNickname { display_name } => {
            rekindle_types::presence::limits::display_name(display_name)
                .map(drop)
                .map_err(|e| reject("display name", &e))
        }
        // The kind is a closed set; that the bytes are of it is
        // `rekindle-image`'s check, on decode.
        IpcRequest::ProfileSetAvatar { image, kind: _ } => avatar(image),
        IpcRequest::SetReadReceiptsEnabled { .. }
        | IpcRequest::SetShareGameTotals { .. }
        | IpcRequest::SetGameDetection { .. }
        | IpcRequest::SetAutoAway { .. }
        | IpcRequest::SetShareCurrentGame { .. }
        | IpcRequest::SetKeepActivityLog { .. } => Ok(()),
        // A window label is the shell's own short name; a subject names a
        // friend by key, a group by id, a community by anchor or name.
        IpcRequest::InfoviewGet { subject, window } => {
            if window.is_empty() || window.len() > crate::host::infoview::MAX_WINDOW_LABEL {
                return Err(IpcResponse::error(400, "invalid window label"));
            }
            match subject {
                rekindle_ipc::protocol::InfoviewSubject::Friend { public_key }
                    if public_key.len() != 64
                        || !public_key.bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    Err(IpcResponse::error(400, "invalid public key"))
                }
                rekindle_ipc::protocol::InfoviewSubject::Community { community }
                    if community.is_empty() || community.len() > 256 =>
                {
                    Err(IpcResponse::error(400, "invalid community"))
                }
                _ => Ok(()),
            }
        }
        // A page is 1–100 entries (the feed keeps at most 500); any row id
        // is a cursor, one no longer stored answers nothing.
        IpcRequest::ActivityList { limit, .. } => {
            if (1..=100).contains(limit) {
                Ok(())
            } else {
                Err(IpcResponse::error(400, format!("invalid limit: {limit}")))
            }
        }
        // Game id 0 is "no database entry", never a game to hide or keep a
        // favourite server for.
        IpcRequest::Servers(ServersRequest::FavouriteAdd { game_id, label, .. }) => {
            if *game_id == 0 {
                return Err(IpcResponse::error(400, "invalid game id: 0"));
            }
            rekindle_types::key_format::text(
                label,
                rekindle_types::game_server::MAX_FAVOURITE_LABEL_LEN,
            )
            .map(|_| ())
            .map_err(|e| IpcResponse::error(400, format!("invalid label: {e}")))
        }
        IpcRequest::GameHide { game_id }
        | IpcRequest::GameUnhide { game_id }
        | IpcRequest::Servers(
            ServersRequest::FavouriteRemove { game_id, .. }
            | ServersRequest::RecentRemove { game_id, .. },
        ) => {
            if *game_id == 0 {
                Err(IpcResponse::error(400, "invalid game id: 0"))
            } else {
                Ok(())
            }
        }
        IpcRequest::AuditExport { since: _, path } => {
            if path.is_empty() || !std::path::Path::new(path).is_absolute() {
                return Err(IpcResponse::error(400, "expected an absolute export path"));
            }
            Ok(())
        }
        IpcRequest::GameLaunch {
            game_id,
            server,
            source,
        } => {
            if server.is_some() != source.names_server() {
                return Err(IpcResponse::error(
                    400,
                    "an installed launch takes no server; every other source one",
                ));
            }
            rekindle_game_detect::launcher::launch_target(
                rekindle_game_detect::GameDatabase::shared(),
                *game_id,
                server.as_ref(),
                rekindle_game_detect::installed::SteamLayout::CURRENT,
            )
            .map(drop)
            .map_err(|e| IpcResponse::error(400, format!("cannot launch: {e}")))
        }
        IpcRequest::LinkOpen { url } => rekindle_link_preview::https_url(url)
            .map(drop)
            .map_err(|e| IpcResponse::error(400, format!("invalid link: {e}"))),
        other => unreachable!("{} is not one of our own requests", other.name()),
    }
}

/// Validate the request and return 400 for its first malformed field.
pub fn validate_request(request: &IpcRequest) -> Checked {
    match request {
        // A passphrase is opaque. A newly chosen passphrase must be nonempty.
        IpcRequest::Lock
        | IpcRequest::Logout
        | IpcRequest::IdentityList
        | IpcRequest::IdentityExport { passphrase: _ }
        | IpcRequest::IdentityRotate { passphrase: _ }
        | IpcRequest::Status
        | IpcRequest::PermissionCatalogue
        | IpcRequest::Shutdown
        | IpcRequest::IdentityShow
        | IpcRequest::PrekeyStatus
        | IpcRequest::FriendList
        | IpcRequest::FriendRequests
        | IpcRequest::FriendInviteCreate
        | IpcRequest::FriendCode
        | IpcRequest::FriendTokenRotate
        | IpcRequest::FriendInviteList
        | IpcRequest::FriendBlockedList
        | IpcRequest::FriendGroupDelete { group_id: _ }
        | IpcRequest::PresenceGet
        | IpcRequest::GameTotalsGet
        | IpcRequest::HiddenGamesGet
        | IpcRequest::InstalledGamesGet
        | IpcRequest::Servers(
            ServersRequest::FavouritesGet | ServersRequest::View | ServersRequest::Refresh,
        )
        | IpcRequest::ProfileBioGet
        | IpcRequest::Undo { id: _ }
        | IpcRequest::AuditVerify
        | IpcRequest::GamePresenceClear
        | IpcRequest::VoiceLeave
        | IpcRequest::VoiceSetMute { .. }
        | IpcRequest::VoiceSetDeafen { .. }
        | IpcRequest::VoiceDevices
        | IpcRequest::VoiceStatus
        | IpcRequest::NetworkStatus
        | IpcRequest::NetworkPeers
        | IpcRequest::PolicyReload
        | IpcRequest::IdentityWipe
        | IpcRequest::QuickWipeDisarm
        | IpcRequest::QuickWipeTrigger
        | IpcRequest::IntentCancel { .. }
        // The bus server owns subscriptions; dispatch refuses them.
        | IpcRequest::Subscribe { .. }
        | IpcRequest::Unsubscribe { .. } => Ok(()),

        IpcRequest::Unlock {
            identity,
            passphrase: _,
        }
        | IpcRequest::IdentityDelete { identity } => public_key(identity, "identity"),
        IpcRequest::IdentityCreate {
            display_name,
            passphrase,
        } => new_identity(display_name.as_deref(), passphrase),
        IpcRequest::IdentityImport { archive, .. } => identity_archive(archive),
        IpcRequest::QuickWipeArm {
            duress_passphrase,
            shortcut,
        } => quick_wipe_arm(duress_passphrase, shortcut.as_deref()),
        IpcRequest::IntentCommit { proof: given, .. } => proof(given),

        IpcRequest::FriendAddFromCode { .. }
        | IpcRequest::FriendAccept { .. }
        | IpcRequest::FriendBlock { .. }
        | IpcRequest::FriendSetNickname { .. }
        | IpcRequest::FriendGroupMove { .. }
        | IpcRequest::FriendReject { .. }
        | IpcRequest::FriendRemove { .. }
        | IpcRequest::FriendCancelRequest { .. }
        | IpcRequest::FriendRetryHandshake { .. }
        | IpcRequest::FriendUnblock { .. }
        | IpcRequest::SessionResetStart { .. }
        | IpcRequest::SessionReinitiate { .. }
        | IpcRequest::SessionResetAccept { .. }
        | IpcRequest::IdentityRotationAccept { .. }
        | IpcRequest::IdentityRotationDecline { .. }
        | IpcRequest::SessionResetDecline { .. }
        | IpcRequest::FriendAddFromInvite { .. }
        | IpcRequest::FriendInviteCancel { .. }
        | IpcRequest::FriendGroupCreate { .. }
        | IpcRequest::FriendGroupRename { .. }
        | IpcRequest::DmSend { .. }
        | IpcRequest::DmTyping { .. }
        | IpcRequest::DmInbox { .. }
        | IpcRequest::DmHistory { .. }
        | IpcRequest::DmMarkRead { .. }
        | IpcRequest::OutboxRetry { .. }
        | IpcRequest::OutboxDiscard { .. } => friends::check(request),
        IpcRequest::GroupDm(GroupDmRequest::Create { .. } | GroupDmRequest::Accept {
.. } | GroupDmRequest::Decline { .. } | GroupDmRequest::Leave { .. } |
GroupDmRequest::Rename { .. } | GroupDmRequest::Invite { .. } |
GroupDmRequest::Send { .. } | GroupDmRequest::Typing { .. } |
GroupDmRequest::List | GroupDmRequest::Messages { .. } |
GroupDmRequest::MarkRead { .. }) | IpcRequest::Lobby(_) |
IpcRequest::DisappearingSet { .. } | IpcRequest::DisappearingGet { .. } => group_dm::check(request),
        IpcRequest::GameInviteSend {
            public_key: key,
            game_id,
            ..
        } => {
            if *game_id == 0 {
                return Err(IpcResponse::error(400, "invalid game id: 0"));
            }
            public_key(key, "public key")
        }
        IpcRequest::AvatarGet { public_key: key }
        | IpcRequest::FriendGameTotalsGet { public_key: key }
        | IpcRequest::FriendBioGet { public_key: key }
        | IpcRequest::IdentitySafetyNumber { peer: key }
        | IpcRequest::IdentityMarkVerified { peer: key }
        | IpcRequest::IdentityClearVerification { peer: key } => public_key(key, "public key"),

        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverPostSkippingLocalPermission { channel, body, reply_to } => {
            channels::check_post(channel, body, reply_to.as_deref())
        }
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverHoldGovernanceOps { community: target }
        | IpcRequest::WebdriverReleaseGovernanceOps { community: target } => community(target),
        IpcRequest::Community(request) => community::check(request),
        IpcRequest::Transfer(request) => transfers::check(request),
        IpcRequest::LocalSearch { scope, query } => local_search::check(scope, query),

        IpcRequest::PresenceSet { .. }
        | IpcRequest::PresenceSetMessage { .. }
        | IpcRequest::ProfileSetNickname { .. }
        | IpcRequest::ProfileSetBio { .. }
        | IpcRequest::SetReadReceiptsEnabled { .. }
        | IpcRequest::SetShareGameTotals { .. }
        | IpcRequest::SetGameDetection { .. }
        | IpcRequest::SetAutoAway { .. }
        | IpcRequest::SetShareCurrentGame { .. }
        | IpcRequest::SetKeepActivityLog { .. }
        | IpcRequest::ActivityList { .. }
        | IpcRequest::InfoviewGet { .. }
        | IpcRequest::GameHide { .. }
        | IpcRequest::GameUnhide { .. }
        | IpcRequest::Servers(
            ServersRequest::FavouriteAdd { .. }
            | ServersRequest::FavouriteRemove { .. }
            | ServersRequest::RecentRemove { .. },
        )
        | IpcRequest::ProfileSetAvatar { .. }
        | IpcRequest::AuditExport { .. }
        | IpcRequest::LinkOpen { .. }
        | IpcRequest::GameLaunch { .. } => own(request),
        IpcRequest::SkinList
        | IpcRequest::SkinGet { .. }
        | IpcRequest::SkinFile { .. }
        | IpcRequest::SkinFrames
        | IpcRequest::SkinImport { .. }
        | IpcRequest::SkinRemove { .. }
        | IpcRequest::SkinSelect { .. }
        | IpcRequest::SkinSetLogin { .. }
        | IpcRequest::SkinKeep { .. }
        | IpcRequest::SkinValidateDraft { .. }
        | IpcRequest::SkinDraftStart { .. }
        | IpcRequest::SkinExportDraft { .. }
        | IpcRequest::SkinDraftCheck { .. }
        | IpcRequest::SkinExportSchema { .. }
        | IpcRequest::RunSkinAction { .. }
        | IpcRequest::SkinSelectionSet { .. }
        | IpcRequest::SkinApplyFailed { .. } => crate::host::skin::check(request),
        IpcRequest::GamePresenceSet {
            game_name,
            game_id: _,
            elapsed_seconds: _,
            server_address,
        } => {
            name(game_name, "game")?;
            opt(server_address.as_deref(), |a| {
                rekindle_types::game_server::ServerAddress::parse(a)
                    .map(drop)
                    .map_err(|e| IpcResponse::error(400, format!("invalid server address: {e}")))
            })
        }

        IpcRequest::VoiceSetDevices { input, output } => {
            use rekindle_types::audio::VoiceStatusNotice;
            if [input, output].into_iter().flatten().any(|id| {
                id.is_empty() || id.len() > 1024 || id.chars().any(char::is_control)
            }) {
                return Err(IpcResponse::error(400, VoiceStatusNotice::InvalidDeviceId.notice()));
            }
            Ok(())
        }
        IpcRequest::VoiceJoin {
            community: c,
            channel: ch,
            muted: _,
            deafened: _,
        } => {
            community(c)?;
            hex16(ch, "voice channel id")
        }

        IpcRequest::AgentRegister {
            name: agent,
            agent_type: _,
            capabilities: caps,
        } => {
            agent_name(agent)?;
            capabilities(caps)
        }
        IpcRequest::AgentRevoke { name: agent } => agent_name(agent),
    }
}

mod channel_admin;
mod channels;
mod community;
mod community_events;
mod community_fields;
mod community_onboarding;
mod community_profile;
mod expressions;
mod friends;
mod group_dm;
mod local_search;
#[cfg(test)]
mod overwrite_target_tests;
mod pins;
mod rich_messaging;
#[cfg(test)]
mod tests;
mod transfers;

/// The conversation a validated `DisappearingSet` or `DisappearingGet` names (plan E7.1): a
/// group's 32-hex id, else a friend's key.
#[must_use]
pub fn conversation_kind(conversation: &str) -> rekindle_types::message::ConversationType {
    if conversation.len() == 32 {
        rekindle_types::message::ConversationType::GroupDm
    } else {
        rekindle_types::message::ConversationType::Dm
    }
}
