//! Friend DTOs (plan E2.1): what `FriendList`, `FriendRequests`,
//! `FriendBlockedList`, `FriendInviteList`, `FriendInviteCreate` and
//! `IdentitySafetyNumber` (plan E2.3) answer.

use serde::{Deserialize, Serialize};

use crate::friend::{FriendshipState, GameInfoState, UserStatus};

/// The group a friend in no group of ours is listed under.
pub const DEFAULT_FRIEND_GROUP: &str = "Friends";

/// The group the buddy list shows a friend in `group` under: the group, or
/// [`DEFAULT_FRIEND_GROUP`] for none.
#[must_use]
pub fn group_label(group: Option<&str>) -> String {
    group.unwrap_or(DEFAULT_FRIEND_GROUP).to_string()
}

/// A friend on the buddy list. Presence is shown only for an accepted
/// friend; a pending one reads offline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Friend {
    pub public_key: String,
    pub display_name: String,
    pub nickname: Option<String>,
    pub status: UserStatus,
    pub status_message: Option<String>,
    pub game_info: Option<GameInfoState>,
    /// Our group they are in, the id the group actions take; `None` for no
    /// group.
    pub group_id: Option<i64>,
    pub group: Option<String>,
    /// The group the buddy list shows them under: `group`, or
    /// [`DEFAULT_FRIEND_GROUP`] for none.
    pub group_label: String,
    pub last_seen_at: Option<i64>,
    pub friendship_state: FriendshipState,
    /// Why the secure session could not be set up, while it is failed.
    pub handshake_error: Option<String>,
    /// Our first contact is being resent from a fresh key (plan E2.4).
    pub handshake_retrying: bool,
    /// Their keys are not signed by the identity we know for them: a trust
    /// alert, shown on their row until it is resolved (plan E2.4, B3).
    pub identity_pin_mismatch: bool,
    /// Why they cannot be put in a new group DM yet; `None` when they can
    /// (plan E2.6, GC3: the picker lists every friend and shows this one
    /// disabled with the reason, never omits them).
    pub group_dm_block: Option<String>,
}

/// Why `friend` cannot be put in a new group DM yet, or `None`. The
/// roster names each member's profile record (plan E2.6) and the invite
/// goes over our pairwise session, so a member is an accepted friend
/// whose profile record we hold. The one check the picker and
/// `group_dm::create` both apply.
#[must_use]
pub fn group_dm_block(friend: &crate::friend::FriendState) -> Option<String> {
    match friend.friendship_state {
        FriendshipState::PendingOut => {
            Some("Waiting for them to accept your friend request".to_string())
        }
        FriendshipState::Removing => Some("Being removed from your friends".to_string()),
        FriendshipState::Accepted if friend.dht_record_key.is_none() => {
            Some("Their profile is not known yet".to_string())
        }
        FriendshipState::Accepted => None,
    }
}

impl Friend {
    /// What we call them: the name we gave them, else their own.
    #[must_use]
    pub fn shown_name(&self) -> &str {
        self.nickname.as_deref().unwrap_or(&self.display_name)
    }

    /// The buddy list's view of `friend`.
    #[must_use]
    pub fn of(friend: &crate::friend::FriendState) -> Self {
        let accepted = friend.friendship_state == FriendshipState::Accepted;
        Self {
            public_key: friend.public_key.clone(),
            display_name: friend.display_name.clone(),
            nickname: friend.nickname.clone(),
            status: if accepted {
                friend.status
            } else {
                UserStatus::Offline
            },
            status_message: friend.status_message.clone().filter(|_| accepted),
            game_info: friend.game_info.clone().filter(|_| accepted),
            group_id: friend.group_id,
            group: friend.group.clone(),
            group_label: group_label(friend.group.as_deref()),
            last_seen_at: friend.last_seen_at,
            friendship_state: friend.friendship_state,
            handshake_error: friend.handshake_error.clone(),
            handshake_retrying: friend.handshake_retrying,
            identity_pin_mismatch: friend.identity_pin_mismatch,
            group_dm_block: group_dm_block(friend),
        }
    }
}

/// An incoming friend request, waiting for our answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRequest {
    pub public_key: String,
    pub display_name: String,
    pub message: String,
    pub received_at: i64,
}

/// A new friend group: what `FriendGroupCreate` answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendGroupCreated {
    /// The id the group actions take.
    pub group_id: i64,
}

/// A blocked identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedUser {
    pub public_key: String,
    pub display_name: String,
    pub blocked_at: i64,
}

/// A friend invite we made that is still open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingInvite {
    pub invite_id: String,
    pub url: String,
    pub created_at: i64,
    pub expires_at: i64,
    /// `pending`, or `responded` once someone's request answered it.
    pub status: String,
    pub accepted_by: Option<String>,
}

/// A new friend invite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteCreated {
    pub url: String,
    pub invite_id: String,
    /// When it was made and when it stops admitting a request (ms; the one
    /// TTL, `invite::FRIEND_INVITE_TTL_SECS`, which the UI shows from here).
    pub created_at: i64,
    pub expires_at: i64,
}

/// Our friend code (plan E2.5, D17): what `FriendCode` and
/// `FriendTokenRotate` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendCodeView {
    /// `rekindle://add/<public key>/<profile key>/<token>`.
    pub url: String,
    pub public_key: String,
    pub profile_key: String,
    /// The friend-request token the code carries.
    pub token: String,
    /// The code as a QR code: one string per row, `1` a dark module,
    /// without the quiet zone.
    pub qr_rows: Vec<String>,
}

/// The Host's QR matrix is empty, nonsquare, oversized or contains invalid modules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid QR module matrix")]
pub struct QrMatrixError;

/// Render Host-provided modules with the library's two-module-per-cell renderer.
/// Filled blocks represent light pixels; callers supply light foreground on dark background.
///
/// # Errors
/// Rejects invalid matrices before entering the renderer's square-matrix API.
pub fn qr_text(rows: &[String]) -> Result<String, QrMatrixError> {
    use qrcode::render::{unicode::Dense1x2, Renderer};
    use qrcode::Color;

    let width = rows.len();
    // Version 40 is the largest standard QR symbol, at 177 modules per side.
    if width == 0
        || width > 177
        || rows.iter().any(|row| {
            row.len() != width || !row.bytes().all(|module| matches!(module, b'0' | b'1'))
        })
    {
        return Err(QrMatrixError);
    }
    let modules: Vec<Color> = rows
        .iter()
        .flat_map(|row| row.bytes())
        .map(|module| {
            if module == b'1' {
                Color::Dark
            } else {
                Color::Light
            }
        })
        .collect();
    Ok(Renderer::<Dense1x2>::new(&modules, width, 4)
        .dark_color(Dense1x2::Light)
        .light_color(Dense1x2::Dark)
        .module_dimensions(1, 1)
        .build())
}

/// Our safety number with a peer and whether we verified it (plan E2.3):
/// what `IdentitySafetyNumber` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafetyNumberView {
    pub peer_key: String,
    /// The 60 digits both sides see, shown as 12 groups of 5.
    pub digits: String,
    /// Signal's scannable form (`CombinedFingerprints`), base64.
    #[serde(with = "crate::base64_bytes")]
    pub scannable: Vec<u8>,
    /// The scannable form as a QR code: one string per row, `1` a dark
    /// module, without the quiet zone.
    pub qr_rows: Vec<String>,
    pub verified: bool,
    pub verified_at: Option<i64>,
    /// The key we verified changed and the change is not acknowledged
    /// yet: the next action toward them is reviewed (`VerifiedKeyChanged`).
    pub changed: bool,
}

#[cfg(test)]
#[path = "friends_qr_tests.rs"]
mod qr_tests;
