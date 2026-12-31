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
use rekindle_types::key_format::{self, KeyFormatError, MAX_NAME_LEN, MAX_TOPIC_LEN};
use rekindle_types::unlock::{EnrolledFactor, FactorId, KEYRING_SECRET_LEN};

use rekindle_ipc::protocol::{factor, FactorRequest, IpcRequest, Refusal, VoiceRequest};

/// Largest identity archive (base64) an import takes: the bus's whole
/// application frame (`framing::MAX_APP_FRAME`, 16 MiB).
const MAX_ARCHIVE_LEN: usize = rekindle_ipc::framing::MAX_APP_FRAME as usize;

/// Largest SSH public key as text: a 16384-bit RSA key is 2764 characters
/// of base64, and its comment comes with it.
const MAX_SSH_KEY_LEN: usize = 4096;

/// Largest page a history or inbox query returns: Discord's message-list
/// `limit` (1-100).
const MAX_PAGE: u32 = 100;

type Checked = Result<(), Refusal>;

/// Map a `key_format` rejection to the 400 the IPC caller sees.
fn reject(label: &str, e: &KeyFormatError) -> Refusal {
    Refusal::new(400, format!("invalid {label}: {e}"))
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
        Err(Refusal::new(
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
        Err(Refusal::new(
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

/// Validate a channel kind string.
fn channel_kind(kind: &str) -> Checked {
    match kind {
        "text" | "voice" | "announcement" | "forum" | "stage" | "directory" | "media"
        | "events" => Ok(()),
        other => Err(Refusal::new(
            400,
            format!(
                "invalid channel kind '{other}' — expected: text, voice, announcement, \
                 forum, stage, directory, media, events"
            ),
        )),
    }
}

/// A factor's secret. An SSH key's is its signature: 64 bytes for Ed25519,
/// 2048 for a 16384-bit RSA key, the largest OpenSSH makes.
fn factor_secret(id: &FactorId, secret: &[u8]) -> Checked {
    let (fits, refused) = match id {
        FactorId::SshKey(_) => (64..=2048, "invalid SSH signature"),
        FactorId::Keyring => (
            KEYRING_SECRET_LEN..=KEYRING_SECRET_LEN,
            "invalid keyring secret",
        ),
    };
    if fits.contains(&secret.len()) {
        Ok(())
    } else {
        Err(Refusal::new(400, refused))
    }
}

fn factor(request: &FactorRequest) -> Checked {
    match request {
        FactorRequest::Query(factor::Query { identity }) => public_key(identity, "identity"),
        FactorRequest::Enrol(factor::Enrol { factor, secret }) => {
            match factor {
                EnrolledFactor::SshKey { id: _, public_key } => {
                    text(public_key, MAX_SSH_KEY_LEN, "SSH key")?;
                }
                EnrolledFactor::Keyring => {}
            }
            factor_secret(&factor.id(), secret)
        }
        FactorRequest::List(factor::List) | FactorRequest::Revoke(factor::Revoke { factor: _ }) => {
            Ok(())
        }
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
        | IpcRequest::Undo { id: _ }
        | IpcRequest::Voice(
            VoiceRequest::Leave(_)
            | VoiceRequest::Status(_)
            | VoiceRequest::SetMuted(_)
            | VoiceRequest::SetDeafened(_),
        )
        | IpcRequest::IntentCancel { .. }
        // The bus server owns subscriptions; dispatch refuses them.
        | IpcRequest::Subscribe { .. }
        | IpcRequest::Unsubscribe { .. } => Ok(()),

        IpcRequest::Factor(request) => factor(request),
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
        IpcRequest::Presence(request) => own_requests::presence(request),
        IpcRequest::Profile(request) => own_requests::profile(request),
        IpcRequest::Preferences(request) => own_requests::preferences(request),
        IpcRequest::Game(request) => own_requests::game(request),

        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverPostSkippingLocalPermission { channel, body, reply_to } => {
            channels::check_post(channel, body, reply_to.as_deref())
        }
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverHoldGovernanceOps { community: target }
        | IpcRequest::WebdriverReleaseGovernanceOps { community: target } => community(target),
        IpcRequest::Community(request) => community::check(request),
        IpcRequest::Transfer(request) => transfers::check(request),
        IpcRequest::Servers(request) => servers::check(request),
        IpcRequest::Host(request) => host::check(request),
        IpcRequest::Skin(request) => crate::host::skin::check(request),

        IpcRequest::Voice(VoiceRequest::Join(join)) => {
            community(&join.community)?;
            hex16(&join.channel, "voice channel id")
        }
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
mod host;
mod identity;
mod local_search;
mod outbox;
#[cfg(test)]
mod overwrite_target_tests;
mod own_requests;
mod pins;
mod reading;
mod rich_messaging;
mod servers;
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
