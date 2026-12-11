//! The group admission before a frame opens (plan E2.6): the friend gate
//! refused a group kind (0x0120-0x0124) or a `StreamRecord`, alone or as a `PreKeyInit`'s first
//! payload, from a sender who is not blocked. The kind is in the header but
//! the group it names is sealed, so the sender is admitted when
//! `rekindle_dm::admit` admits it for one of the groups we hold; the
//! lifecycle step then checks the group the opened frame names. Friendship,
//! presence and profile kinds are never admitted here.

use rekindle_codec::capnp_codec::direct::{DirectBody, DmContent, DmTypeId, GroupId};
use rekindle_db::ratchet::{Admit, Verdict};
use rekindle_dm::admission::{is_group_kind, GroupFrame};
use rekindle_dm::{AcceptedGroup, Admission};

use crate::operations::friend::FriendHost;

/// Whether `sender` (not blocked: the friend gate's block check ran
/// first) may deliver `kind`, alone or opening a session (`init`), as a
/// member of a group we hold. Fails closed when the groups are unreadable.
pub async fn admitted(host: &dyn FriendHost, sender: &str, kind: DmTypeId, init: bool) -> bool {
    if !is_group_kind(kind) && kind != DmTypeId::StreamRecord && kind != DmTypeId::DisappearingTimer
    {
        return false;
    }
    let groups = match host.group_dm() {
        Ok(deps) => match deps.groups().await {
            Ok(groups) => groups,
            Err(e) => {
                tracing::warn!(error = %e, "groups unreadable; failing closed");
                return false;
            }
        },
        Err(_) => return false,
    };
    let admitted = groups.iter().any(|g| {
        let held = [AcceptedGroup {
            group_id: &g.group_id,
            roster: &g.roster,
        }];
        let named = if kind == DmTypeId::StreamRecord {
            GroupFrame::StreamRecord {
                group_id: Some(&g.group_id),
            }
        } else if kind == DmTypeId::DisappearingTimer {
            GroupFrame::DisappearingTimer {
                group_id: Some(&g.group_id),
            }
        } else {
            GroupFrame::Kind {
                kind,
                group_id: Some(&g.group_id),
            }
        };
        let frame = if init {
            GroupFrame::PreKeyInit { first: &named }
        } else {
            named
        };
        rekindle_dm::admit(sender, false, &frame, &held) == Admission::Admit
    });
    if admitted {
        tracing::debug!(from = %sender, ?kind, "admitted as a group member");
    }
    admitted
}

/// Whether a session `sender` opens with the pairwise group control `kind`
/// is refused only for now (real-app finding GD1): they are on the
/// creator-signed roster of an invite we hold and have not answered. E2.6
/// admits a member's session only for a group we accepted, so nothing is
/// opened or stored; the call is answered retry later, and the sender's
/// receipted `friend_handshake` stream sends it again once our accept
/// commits (our decline or the invite's expiry ends it: then refused). A
/// sender on no invite we hold stays refused. Fails closed (`false`) when
/// the invites are unreadable.
pub(crate) async fn invited_member(host: &dyn FriendHost, sender: &str, kind: DmTypeId) -> bool {
    if !super::opens_member_session(kind) {
        return false;
    }
    let Ok(deps) = host.group_dm() else {
        return false;
    };
    match deps.invites().await {
        Ok(invites) => invites
            .iter()
            .any(|p| p.invite.roster.iter().any(|m| m.identity == sender)),
        Err(e) => {
            tracing::warn!(error = %e, "group invites unreadable; failing closed");
            false
        }
    }
}

/// The ratchet gate of a group key frame (`GroupDmAccept`, alone or as an
/// init's first message) from `sender` (defect 83): its plaintext is
/// deferred when it names a group we hold whose roster shows `sender` at
/// another membership generation than the frame speaks for. Such a frame
/// is a new admission whose grow has not reached us (or an ended one):
/// nothing of it is stored, so no session of an admission we do not hold
/// exists here, and its copy is answered later. `None` for any other
/// kind; `Err` when the groups are unreadable (not judged).
pub(crate) async fn key_frame_gate(
    host: &dyn FriendHost,
    sender: &str,
    kind: DmTypeId,
) -> Result<Option<Admit>, Unreadable> {
    if kind != DmTypeId::GroupDmAccept {
        return Ok(None);
    }
    let Ok(deps) = host.group_dm() else {
        return Ok(None);
    };
    let unreadable = |e: rekindle_dm::DmError| {
        tracing::warn!(error = %e, "groups unreadable; a group key frame is not judged");
        Unreadable
    };
    let me = deps.own_identity();
    let mut held = Vec::new();
    for g in deps.groups().await.map_err(unreadable)? {
        let (Some(current), Some(own_current)) = (
            g.roster.member(sender).map(|m| m.membership_generation),
            g.roster.member(&me).map(|m| m.membership_generation),
        ) else {
            continue;
        };
        let ended = deps
            .ended_admissions(&g.group_id, sender)
            .await
            .map_err(unreadable)?;
        let own_ended = deps
            .ended_admissions(&g.group_id, &me)
            .await
            .map_err(unreadable)?;
        held.push(HeldAdmission {
            group_id: g.group_id,
            current,
            ended,
            own_current,
            own_ended,
        });
    }
    Ok(Some(Box::new(move |plaintext: &[u8]| {
        admits(&held, plaintext)
    })))
}

/// The sender's admissions in one group we hold.
struct HeldAdmission {
    group_id: GroupId,
    /// The generation our roster shows for them.
    current: [u8; 16],
    /// The generations of theirs our roster ended.
    ended: Vec<[u8; 16]>,
    /// Ours, as its recipient (#124): the generation our roster shows.
    own_current: [u8; 16],
    /// The generations of ours a re-admission ended.
    own_ended: Vec<[u8; 16]>,
}

/// The gate's judgement of a key frame's `plaintext` against `held`, for
/// a `GroupDmAccept` naming a group we hold. A key is bound to both
/// admissions (#124): its sender's and ours as its recipient, each judged
/// against our roster and combined by `rekindle_dm::both_admissions`:
/// - at the generations our roster shows for both: admitted;
/// - at one our roster ended, either side: consumed ([`Verdict::Consume`]). Carried by
///   a PreKeyInit it is rolled back unopened and answered as received; over
///   a session that exists, `on_member_key` consumes it as stale. Never
///   deferred, so a friend's chain is never pinned behind it;
/// - at one never seen, either side (and neither ended): deferred, until
///   its grow reaches us.
///
/// A group we do not hold, or anything that is no key frame, is admitted
/// here and judged as before: over an established session it is still
/// refused (ruling Q1). A sender on none of our rosters never reaches the
/// gate: admission refuses their frame before any prekey is looked up.
fn admits(held: &[HeldAdmission], plaintext: &[u8]) -> Verdict {
    let Ok(content) = DmContent::decode(plaintext) else {
        return Verdict::Admit;
    };
    let Ok(DirectBody::GroupDmAccept(frame)) =
        DirectBody::decode(DmTypeId::GroupDmAccept, &content.payload)
    else {
        return Verdict::Admit;
    };
    let Some(h) = held.iter().find(|h| h.group_id == frame.group_id) else {
        return Verdict::Admit;
    };
    let sent = rekindle_dm::key_admission(h.current, &h.ended, frame.membership_generation);
    let received =
        rekindle_dm::key_admission(h.own_current, &h.own_ended, frame.recipient_generation);
    match rekindle_dm::both_admissions(sent, received) {
        rekindle_dm::KeyAdmission::Current => Verdict::Admit,
        rekindle_dm::KeyAdmission::Ended => Verdict::Consume,
        rekindle_dm::KeyAdmission::NotYet => Verdict::Defer,
    }
}

/// The groups could not be read: a frame the gate needs is not judged.
#[derive(Debug)]
pub(crate) struct Unreadable;

#[cfg(test)]
#[path = "admission_tests.rs"]
mod tests;
