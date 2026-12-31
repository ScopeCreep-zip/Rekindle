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
use rekindle_ipc::protocol::{factor, FactorRequest, IpcRequest, IpcResponse, ServersRequest};

/// Largest identity archive (base64) an import takes: the bus's whole
/// application frame (`framing::MAX_APP_FRAME`, 16 MiB).
const MAX_ARCHIVE_LEN: usize = rekindle_ipc::framing::MAX_APP_FRAME as usize;

/// Largest SSH public key as text: a 16384-bit RSA key is 2764 characters
/// of base64, and its comment comes with it.
const MAX_SSH_KEY_LEN: usize = 4096;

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

/// An SSH key's signature: 64 bytes for Ed25519, 2048 for a 16384-bit RSA
/// key, the largest OpenSSH makes.
fn ssh_signature(signature: &[u8]) -> Checked {
    if (64..=2048).contains(&signature.len()) {
        Ok(())
    } else {
        Err(IpcResponse::error(400, "invalid SSH signature"))
    }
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

/// Validate every field of `request`. The first malformed field answers
/// 400; nothing past this point sees malformed input.
pub fn validate_request(request: &IpcRequest) -> Checked {
    match request {
        IpcRequest::GroupCall(request) => group_calls::check(request),
        IpcRequest::Identity(request) => identity::check(request),
        IpcRequest::QuickWipe(request) => identity::quick_wipe(request),
        // None of the node's own requests has a field.
        IpcRequest::Node(_)
        | IpcRequest::Factor(FactorRequest::SshKeyList(_) | FactorRequest::SshKeyRevoke(factor::SshKeyRevoke { id: _ }))
        | IpcRequest::PermissionCatalogue
        | IpcRequest::PrekeyStatus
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
        | IpcRequest::NetworkStatus
        | IpcRequest::NetworkPeers
        | IpcRequest::PolicyReload
        | IpcRequest::IntentListHeld
        | IpcRequest::IntentCancel { .. }
        // The bus server owns subscriptions; dispatch refuses them.
        | IpcRequest::Subscribe { .. }
        | IpcRequest::Unsubscribe { .. } => Ok(()),

        IpcRequest::Factor(FactorRequest::Query(factor::Query { identity })) => {
            public_key(identity, "identity")
        }
        IpcRequest::Factor(FactorRequest::SshKeyEnrol(factor::SshKeyEnrol { key, signature })) => {
            text(&key.public_key, MAX_SSH_KEY_LEN, "SSH key")?;
            ssh_signature(signature)
        }
        IpcRequest::IntentCommit { proof: given, .. } => proof(given),

        IpcRequest::Friend(request) => friends::check(request),
        IpcRequest::Dm(request) => dm::check(request),
        IpcRequest::Outbox(request) => outbox::check(request),
        IpcRequest::Disappearing(request) => disappearing::check(request),
        IpcRequest::GroupDm(request) => group_dm::check(request),
        IpcRequest::Lobby(request) => group_dm::lobby(request),
        IpcRequest::Reading(request) => reading::check(request),
        IpcRequest::Following(request) => following::check(request),
        IpcRequest::Draft(request) => drafts::check(request),
        // Its ids and names are checked as they are decoded.
        IpcRequest::Workspace(_) => Ok(()),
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
        | IpcRequest::FriendBioGet { public_key: key } => public_key(key, "public key"),

        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverPostSkippingLocalPermission { channel, body, reply_to } => {
            channels::check_post(channel, body, reply_to.as_deref())
        }
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverHoldGovernanceOps { community: target }
        | IpcRequest::WebdriverReleaseGovernanceOps { community: target } => community(target),
        IpcRequest::MediaDevicesGet => Ok(()),
        IpcRequest::SetMediaDevice { choice } => crate::host::media_devices::validate(choice),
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
        IpcRequest::Skin(request) => crate::host::skin::check(request),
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
            public_key: key,
            name: agent,
            agent_type: _,
            capabilities: caps,
        } => {
            // Bus credentials are raw Noise keys, not identity identifiers.
            // Grant storage canonicalizes their hex spelling after decoding.
            let mut decoded = [0_u8; 32];
            hex::decode_to_slice(key, &mut decoded)
                .map_err(|_| IpcResponse::error(400, "invalid agent public key"))?;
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
mod disappearing;
mod dm;
mod drafts;
mod expressions;
mod following;
mod friends;
mod group_calls;
mod group_dm;
mod identity;
mod local_search;
mod outbox;
#[cfg(test)]
mod overwrite_target_tests;
mod pins;
mod reading;
mod rich_messaging;
#[cfg(test)]
mod tests;
mod transfers;

/// The conversation a validated timer request names (plan E7.1): a group's
/// 32-hex id, else a friend's key.
#[must_use]
pub fn conversation_kind(conversation: &str) -> rekindle_types::message::ConversationType {
    if conversation.len() == 32 {
        rekindle_types::message::ConversationType::GroupDm
    } else {
        rekindle_types::message::ConversationType::Dm
    }
}
