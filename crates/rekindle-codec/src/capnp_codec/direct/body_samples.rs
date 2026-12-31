//! One body of every kind that has one, and what the samples are built
//! from.

use super::ring_samples::{control_samples, ring_samples};
use super::*;
use crate::message::envelope::InboxCapability;

pub(super) fn s(text: &str) -> String {
    text.to_string()
}

pub(super) fn dht_key() -> String {
    format!("VLD0:{}", "A".repeat(43))
}

/// A full roster of three.
pub(super) fn roster() -> Vec<rekindle_types::group_dm::GroupDmRosterMember> {
    ['a', 'b', 'c']
        .into_iter()
        .map(|n| rekindle_types::group_dm::GroupDmRosterMember {
            membership_generation: [1; 16],
            identity: n.to_string().repeat(64),
            profile_record_key: dht_key(),
            display_name: format!("member {n}"),
        })
        .collect()
}

/// One body of every kind that has one.
pub(super) fn body_samples() -> Vec<DirectBody> {
    let id = [0xA1; 16];
    let mut bodies = vec![
        DirectBody::FriendRequest(FriendRequest {
            display_name: s("Alice"),
            message: s("hi"),
            profile_dht_key: dht_key(),
            route_blob: vec![9; 64],
            mailbox_dht_key: dht_key(),
            auth: RequestAuth::Invite(s("inv_01")),
            reply: InboxCapability {
                record_key: dht_key(),
                writer: "w".repeat(93),
            },
            chain_record_key: dht_key(),
        }),
        DirectBody::RelayEnvelope(RelayEnvelope {
            target_pubkey: "ab".repeat(32),
            inner_payload: vec![1, 2, 3],
        }),
        DirectBody::SessionResetRequest(SessionResetRequest {
            reason: s("decrypt failures"),
        }),
        DirectBody::SessionResetAccept,
        DirectBody::SessionResetDecline(SessionResetDecline { reason: s("no") }),
        DirectBody::PreKeyRejected(PreKeyRejected {
            signed_prekey_id: 7,
            one_time_prekey_id: Some(9),
            pq_prekey: PqPrekey::OneTime(11),
            base_key_hash: [0xC4; 32],
        }),
        DirectBody::PreKeyRejected(PreKeyRejected {
            signed_prekey_id: 7,
            one_time_prekey_id: None,
            pq_prekey: PqPrekey::LastResort(3),
            base_key_hash: [0xC5; 32],
        }),
        DirectBody::DmText(DmText {
            client_id: id,
            body: s("hello"),
            reply_to: Some([0xB2; 16]),
            expire_seconds: 86_400,
        }),
        DirectBody::DmAck(super::DmAck {
            stream_seqs: vec![1, 7, u64::MAX],
            stream_epoch: Some(rekindle_types::epoch::Epoch::restored(u64::MAX)),
            through: 5,
        }),
        DirectBody::DmAck(super::DmAck {
            stream_seqs: Vec::new(),
            stream_epoch: None,
            through: 5,
        }),
        DirectBody::FriendAccept(FriendAccept {
            profile_dht_key: dht_key(),
            route_blob: vec![8; 32],
            mailbox_dht_key: dht_key(),
            friends_key: FriendsKey {
                epoch: 1,
                key: [7; 32],
            },
            chain_record_key: dht_key(),
        }),
        DirectBody::Unfriended,
        DirectBody::UnfriendedAck,
        DirectBody::ProfileKeyRotated(ProfileKeyRotated {
            new_profile_dht_key: dht_key(),
        }),
        DirectBody::FriendsKey(FriendsKey {
            epoch: 7,
            key: [0x5A; 32],
        }),
        DirectBody::StreamRecord(StreamRecord {
            record_key: dht_key(),
            group_id: None,
        }),
        DirectBody::StreamRecord(StreamRecord {
            record_key: dht_key(),
            group_id: Some([0x6D; 16]),
        }),
        DirectBody::IdentityRotated(IdentityRotated {
            new_identity: [3; 32],
            sig_old: [4; 64],
            sig_new: [5; 64],
        }),
        DirectBody::DmEdit(DmEdit {
            target_client_id: id,
            body: s("hello!"),
            edited_at: 1_700_000_000_000,
        }),
        DirectBody::DmDelete(DmDelete {
            target_client_id: id,
        }),
        DirectBody::DmReaction(DmReaction {
            target_client_id: id,
            emoji: s("👍"),
            add: true,
        }),
        DirectBody::GroupDmInvite(GroupDmInvite {
            group_id: [0x6D; 16],
            name: s("raid night"),
            roster: roster(),
            creator_sender_key: [0x5E; 32],
            epoch: 0,
            signature: [0x51; 64],
            creator_chain_key: dht_key(),
            rendezvous_key: dht_key(),
            slot: 2,
            slot_writer: s("VLD0:writer"),
            slots: vec![0, 1, 2],
        }),
        DirectBody::GroupDmAccept(GroupDmAccept {
            group_id: [0x6D; 16],
            epoch: 2,
            sender_key: [0x5F; 32],
            chain_record_key: dht_key(),
            membership_generation: [7; 16],
            recipient_generation: [8; 16],
        }),
        DirectBody::GroupDmDecline(GroupDmDecline {
            membership_generation: [1; 16],
            group_id: [0x6D; 16],
        }),
        DirectBody::GroupDmLeave(GroupDmLeave {
            membership_generation: [1; 16],
            group_id: [0x6D; 16],
            epoch: 3,
        }),
        DirectBody::GroupDmRosterGrow(GroupDmRosterGrow {
            invite: GroupDmInvite {
                group_id: [0x6D; 16],
                name: s("raid night"),
                roster: roster(),
                creator_sender_key: [0x5E; 32],
                epoch: 1,
                signature: [0x51; 64],
                creator_chain_key: dht_key(),
                rendezvous_key: dht_key(),
                slot: 1,
                slot_writer: s("VLD0:writer"),
                slots: vec![0, 1, 2],
            },
        }),
        DirectBody::GroupDmRename(GroupDmRename {
            group_id: [0x6D; 16],
            name: s("raid night II"),
        }),
        DirectBody::GroupContent(GroupContent {
            group_id: [0x6D; 16],
            epoch: 3,
            sealed: vec![0xC1; 48],
        }),
        DirectBody::LobbyOpen(LobbyOpen {
            lobby_id: [0x1B; 16],
            game_id: 4181,
        }),
        DirectBody::LobbyJoin(LobbyRef {
            lobby_id: [0x1B; 16],
        }),
        DirectBody::LobbyLeave(LobbyRef {
            lobby_id: [0x1B; 16],
        }),
        DirectBody::LobbyLaunch(LobbyLaunch {
            lobby_id: [0x1B; 16],
            server: rekindle_types::game_server::ServerAddress::parse("203.0.113.7:27015").unwrap(),
        }),
        DirectBody::LobbyClose(LobbyRef {
            lobby_id: [0x1B; 16],
        }),
        DirectBody::RelayOffer(RelayOffer {
            relay_route_blob: vec![6; 40],
            relay_pseudonym: "cd".repeat(32),
        }),
        DirectBody::RelayWithdraw(RelayWithdraw {
            relay_pseudonym: "cd".repeat(32),
        }),
        DirectBody::RelayOfferAck(RelayOfferAck {
            ok: false,
            reason: s("pool full"),
        }),
        DirectBody::StatusRequest(StatusRequest {
            target_pubkey: "ef".repeat(32),
        }),
        DirectBody::StatusResponse(StatusResponse {
            target_pubkey: "ef".repeat(32),
            status: s("away"),
            status_message: Some(s("brb")),
            last_seen: 1_700_000_000,
            route_blob: vec![7; 20],
        }),
        DirectBody::DisappearingTimer(body::timer_sample()),
        DirectBody::GameInvite(body::game_invite_sample()),
        DirectBody::ProfileBio(body::profile_bio_sample()),
        DirectBody::GameTotals(body::game_totals_sample()),
        DirectBody::CreatorInvite(CreatorInvite {
            anchor: dht_key(),
            community_name: s("LAN Party"),
        }),
        DirectBody::CreatorAccept(CreatorAccept {
            anchor: dht_key(),
            pseudonym: [0x5A; 32],
            signature: [0xC3; 64],
        }),
        DirectBody::CreatorDecline(CreatorDecline { anchor: dht_key() }),
        DirectBody::CreatorWithdrawn(CreatorWithdrawn { anchor: dht_key() }),
        DirectBody::CreatorJoin(CreatorJoin {
            anchor: dht_key(),
            invite: format!(
                "rekindle://invite/{}/{}/{}/{}/7/3",
                dht_key(),
                dht_key(),
                "ab".repeat(16),
                "cd".repeat(32)
            ),
        }),
        DirectBody::CallInvite(CallInvite {
            call_id: "0a".repeat(16),
            offer_kind: 1,
            initiator_pubkey: "ab".repeat(32),
            initiator_x25519_pub: vec![2; 32],
            expires_at_ms: 30_000,
            video_decode_codecs: vec![s("vp9"), s("h264")],
        }),
        DirectBody::CallRinging(CallRinging {
            call_id: "0a".repeat(16),
        }),
        DirectBody::CallAccept(CallAccept {
            call_id: "0a".repeat(16),
            acceptor_x25519_pub: vec![3; 32],
            video_decode_codecs: vec![s("vp8")],
        }),
        DirectBody::CallDecline(CallClosed {
            call_id: "0a".repeat(16),
            reason: s("busy"),
        }),
        DirectBody::CallEnd(CallClosed {
            call_id: "0a".repeat(16),
            reason: String::new(),
        }),
        DirectBody::CallMediaState(CallMediaState {
            call_id: "0a".repeat(16),
            audio: true,
            video: false,
            screen: true,
            timestamp_ms: 5,
        }),
        DirectBody::CallReaction(CallReaction {
            call_id: "0a".repeat(16),
            emoji: s("❤️"),
            timestamp_ms: 6,
        }),
        DirectBody::GroupCallOffer(GroupCallOffer {
            call_id: "0b".repeat(16),
            offer_kind: 0,
            initiator_pubkey: "ab".repeat(32),
            initiator_x25519_pub: vec![4; 32],
            participants: vec!["cd".repeat(32), "ef".repeat(32)],
            wrapped_call_key: vec![5; 60],
            expires_at_ms: 60_000,
            group_id: Some("0c".repeat(16)),
        }),
        DirectBody::DmVideoFragment(DmVideoFragment {
            stream_id: [6; 16],
            frame_seq: 9,
            fragment_index: 1,
            fragment_count: 3,
            keyframe: true,
            codec: s("vp9"),
            timestamp: 33,
            chunk: vec![7; 900],
        }),
        DirectBody::RegisterPushRelay(RegisterPushRelay {
            device_push_token: s("tok"),
            platform: s("fcm"),
            record_keys: vec![dht_key(), dht_key()],
        }),
        DirectBody::UnregisterPushRelay(UnregisterPushRelay {
            device_push_token: s("tok"),
        }),
        DirectBody::WakeNotify(WakeNotify { ts: 1_700_000_000 }),
        DirectBody::ReadUpTo(ReadUpTo {
            place: rekindle_types::epoch::StreamPlace {
                epoch: rekindle_types::epoch::Epoch::restored(3),
                seq: 42,
            },
        }),
        DirectBody::Typing(Typing { typing: true }),
        DirectBody::RetryRequest(RetryRequest {
            msg_id: [4; 32],
            observed_ratchet_key: [5; 32],
            ts: 1_700_000_000_000,
        }),
    ];
    bodies.extend(control_samples());
    bodies.extend(ring_samples(id));
    bodies
}
