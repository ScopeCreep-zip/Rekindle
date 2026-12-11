//! A group key frame from a sender on none of our rosters, naming a group
//! we hold (defect 83): the member a grow re-admits or adds, whose accept
//! reached us before that grow did (a stale departure of theirs may have
//! removed them first). Refused, their row would end for good and we would
//! never hold their key; it is answered later instead, and admitted once
//! the grow puts them on the roster. Which group it names is sealed, so
//! the frame is decrypted under a rollback to read it: nothing is stored,
//! and a frame naming no group we hold stays refused.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rekindle_codec::capnp_codec::direct::{DirectBody, DmContent, DmTypeId, FrameBody, GroupId};
use rekindle_db::ratchet::{self, Admit};

use crate::operations::dm::frame::{ad_extra, init_from_body, peer_address, ratchet_message};
use crate::operations::friend::FriendHost;

/// Whether `body`, a group key frame (`kind`) from `sender`, names a group
/// we hold. Read under a rollback: the step is always deferred.
pub(super) async fn names_held_group(
    host: &dyn FriendHost,
    sender: [u8; 32],
    sender_hex: &str,
    body: &FrameBody,
    kind: DmTypeId,
) -> bool {
    if kind != DmTypeId::GroupDmAccept {
        return false;
    }
    let Ok(groups) = (match host.group_dm() {
        Ok(deps) => deps.groups().await,
        Err(_) => return false,
    }) else {
        return false;
    };
    let held: Vec<GroupId> = groups.into_iter().map(|g| g.group_id).collect();
    let named = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&named);
    let admit: Admit = Box::new(move |plaintext: &[u8]| {
        let names = DmContent::decode(plaintext).is_ok_and(|content| {
            matches!(
                DirectBody::decode(DmTypeId::GroupDmAccept, &content.payload),
                Ok(DirectBody::GroupDmAccept(frame)) if held.contains(&frame.group_id)
            )
        });
        seen.store(names, Ordering::Relaxed);
        false
    });
    let (Ok(db), Ok(local), Ok(peer)) = (host.db(), host.local_party(), peer_address(sender_hex))
    else {
        return false;
    };
    let _deferred = match body {
        FrameBody::PreKeyInit(init) => ratchet::accept_init(
            &db,
            &local,
            &peer,
            init_from_body(sender, init),
            ratchet::Reinitiation::Refused,
            &ad_extra(kind),
            kind.as_u16(),
            Some(admit),
        )
        .await
        .map(drop),
        FrameBody::Ratchet(message) => ratchet::decrypt_and_record_inbound(
            &db,
            &local,
            &peer,
            ratchet_message(message),
            &ad_extra(kind),
            kind.as_u16(),
            Some(admit),
        )
        .await
        .map(drop),
        FrameBody::Sealed(_) => return false,
    };
    named.load(Ordering::Relaxed)
}
