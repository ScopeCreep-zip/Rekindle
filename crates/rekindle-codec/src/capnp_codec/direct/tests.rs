//! Every body round-trips, and the handshake frames fit Veilid's message
//! cap with the `'D'` tag at their worst case (plan C7.25's sizes: a
//! 4 KiB route blob, display name and message at their bounds in 4-byte
//! characters and a full PQXDH init). No frame carries a bundle since
//! plan E2.4.

use super::body_samples::{body_samples, dht_key, s};
use super::frame::tests::init;
use super::*;
use crate::message::envelope::InboxCapability;
use rekindle_types::dht_layout::MAX_APP_MESSAGE_LEN;

/// ML-KEM-768 ciphertext.
pub(super) const ML_KEM_CIPHERTEXT_LEN: usize = 1_088;
/// 3.5× the largest 1-hop route blob measured (1,178 B).
pub(super) const ROUTE_BLOB_LEN: usize = 4_096;
/// The AEAD tag on a ratchet or HPKE ciphertext.
const AEAD_TAG_LEN: usize = 16;

fn widest(chars: usize) -> String {
    "😀".repeat(chars)
}

/// The kinds §6 allocates whose bodies a later step defines, and the
/// PreKeyInit, which is a frame.
const NO_BODY_YET: [DmTypeId; 1] = [DmTypeId::PreKeyInit];

#[test]
fn every_body_round_trips_under_its_kind() {
    let samples = body_samples();
    for body in &samples {
        let bytes = body.encode();
        assert_eq!(
            DirectBody::decode(body.type_id(), &bytes.unwrap()).as_ref(),
            Ok(body),
            "{:?}",
            body.type_id()
        );
    }
    // Every allocated kind is either sampled or waits for its step.
    for kind in DmTypeId::ALL {
        let sampled = samples.iter().any(|b| b.type_id() == *kind);
        assert_ne!(sampled, NO_BODY_YET.contains(kind), "{kind:?}");
    }
    for kind in NO_BODY_YET {
        assert!(matches!(
            DirectBody::decode(kind, &[]),
            Err(CodecError::UnknownVariant(_))
        ));
    }
}

#[test]
fn absent_optionals_round_trip_and_bad_lengths_are_refused() {
    let text = DirectBody::DmText(DmText {
        client_id: [1; 16],
        body: s("x"),
        reply_to: None,
        expire_seconds: 0,
    });
    assert_eq!(
        DirectBody::decode(DmTypeId::DmText, &text.encode().unwrap()),
        Ok(text)
    );
    let request = DirectBody::FriendRequest(FriendRequest {
        display_name: s("A"),
        message: String::new(),
        profile_dht_key: dht_key(),
        route_blob: Vec::new(),
        mailbox_dht_key: dht_key(),
        auth: RequestAuth::Token("a".repeat(26)),
        reply: InboxCapability {
            record_key: dht_key(),
            writer: "w".repeat(93),
        },
        chain_record_key: dht_key(),
    });
    assert_eq!(
        DirectBody::decode(DmTypeId::FriendRequest, &request.encode().unwrap()),
        Ok(request)
    );

    // A 15-byte client id is not a UUID.
    let bytes = encode_root::<crate::direct_capnp::dm_delete::Owned>(|mut b| {
        b.set_target_client_id(&[1; 15]);
        Ok(())
    });
    assert!(DirectBody::decode(DmTypeId::DmDelete, &bytes.unwrap()).is_err());
    // An empty-bodied kind with bytes, and bytes of another kind.
    assert!(DirectBody::decode(DmTypeId::UnfriendedAck, &[0]).is_err());
    assert!(DirectBody::decode(DmTypeId::DmText, &[0xFF; 3]).is_err());
}

/// The `'D'` datagram length of `frame`.
pub(super) fn datagram_len(frame: &DmFrame) -> usize {
    1 + frame.encode().unwrap().len()
}

/// A PreKeyInit whose first payload is `body`, at full PQXDH size.
pub(super) fn pre_key_init(body: &DirectBody) -> DmFrame {
    let content = DmContent {
        stream_place: None,
        chain_seq: 0,
        content_hint: ContentHint::Resendable,
        time: rekindle_types::hybrid_time::HybridTime {
            wall_ms: u64::MAX,
            tick: u32::MAX,
        },
        payload: body.encode().unwrap(),
    };
    DmFrame {
        type_id: DmTypeId::PreKeyInit,
        sender: [0x77; 32],
        body: FrameBody::PreKeyInit(init(
            body.type_id(),
            content.encode().unwrap().len() + AEAD_TAG_LEN,
        )),
    }
}

/// A sealed frame of `body`.
fn sealed(body: &DirectBody) -> DmFrame {
    let content = SealedContent {
        nonce: [0x5A; 16],
        sent_at_ms: u64::MAX,
        payload: body.encode().unwrap(),
    };
    DmFrame {
        type_id: body.type_id(),
        sender: [0x77; 32],
        body: FrameBody::Sealed(SealedBody {
            enc: [0x44; 32],
            ciphertext: vec![0x5A; content.encode().unwrap().len() + AEAD_TAG_LEN],
            signature: [0x66; 64],
        }),
    }
}

#[test]
fn a_pre_key_init_carrying_session_reset_accept_fits() {
    let len = datagram_len(&pre_key_init(&DirectBody::SessionResetAccept));
    assert!(
        len <= MAX_APP_MESSAGE_LEN,
        "PreKeyInit(SessionResetAccept) {len} B"
    );
}

#[test]
fn every_sealed_handshake_frame_fits() {
    let frames = [
        sealed(&DirectBody::FriendRequest(FriendRequest {
            display_name: widest(rekindle_types::presence::limits::MAX_DISPLAY_NAME_LEN),
            message: widest(rekindle_types::key_format::MAX_MESSAGE_LEN),
            profile_dht_key: dht_key(),
            route_blob: vec![0xAB; ROUTE_BLOB_LEN],
            mailbox_dht_key: dht_key(),
            auth: RequestAuth::Invite("0f".repeat(18)),
            reply: InboxCapability {
                record_key: dht_key(),
                writer: "w".repeat(93),
            },
            chain_record_key: dht_key(),
        })),
        sealed(&DirectBody::SessionResetRequest(SessionResetRequest {
            reason: widest(256),
        })),
        sealed(&DirectBody::SessionResetDecline(SessionResetDecline {
            reason: widest(256),
        })),
    ];
    for frame in frames {
        assert_eq!(
            DmFrame::decode(&frame.encode().unwrap()).as_ref(),
            Ok(&frame)
        );
        let len = datagram_len(&frame);
        assert!(len <= MAX_APP_MESSAGE_LEN, "{:?} {len} B", frame.type_id);
    }
}

/// G6: what a peer writes is held to the IPC path's rules on receive —
/// lengths, no control or hidden format characters (bidi overrides
/// included), and keys in their shapes.
#[test]
fn bodies_a_peer_could_abuse_are_refused() {
    let request = |display_name: String, message: String, profile: String| {
        DirectBody::FriendRequest(FriendRequest {
            display_name,
            message,
            profile_dht_key: profile,
            route_blob: Vec::new(),
            mailbox_dht_key: String::new(),
            auth: RequestAuth::Token("a".repeat(26)),
            reply: InboxCapability {
                record_key: dht_key(),
                writer: "w".repeat(93),
            },
            chain_record_key: dht_key(),
        })
    };
    let max_name = rekindle_types::presence::limits::MAX_DISPLAY_NAME_LEN;
    let max_note = rekindle_types::key_format::MAX_NOTE_LEN;
    let refused = [
        request("a".repeat(max_name + 1), s("hi"), dht_key()),
        request(s("Ann\u{202E}gpj.exe"), s("hi"), dht_key()),
        request(s("Ann"), "x".repeat(max_note + 1), dht_key()),
        request(s("Ann"), s("hi\u{2066}"), dht_key()),
        request(s("Ann"), s("hi\u{7}"), dht_key()),
        request(s("Ann"), s("hi"), String::new()),
        request(s("Ann"), s("hi"), s("not a key")),
        DirectBody::DmText(DmText {
            client_id: [1; 16],
            body: s("  "),
            reply_to: None,
            expire_seconds: 0,
        }),
        DirectBody::DmText(DmText {
            client_id: [1; 16],
            body: "x".repeat(rekindle_types::key_format::MAX_MESSAGE_LEN + 1),
            reply_to: None,
            expire_seconds: 0,
        }),
        DirectBody::DmText(DmText {
            client_id: [1; 16],
            body: s("pay \u{202E}0001$"),
            reply_to: None,
            expire_seconds: 0,
        }),
        DirectBody::DmReaction(DmReaction {
            target_client_id: [1; 16],
            emoji: String::new(),
            add: true,
        }),
        DirectBody::SessionResetRequest(SessionResetRequest {
            reason: "x".repeat(max_note + 1),
        }),
        DirectBody::ProfileKeyRotated(ProfileKeyRotated {
            new_profile_dht_key: s("VLD0:short"),
        }),
        DirectBody::StatusResponse(StatusResponse {
            target_pubkey: s("Bob"),
            status: s("away"),
            status_message: None,
            last_seen: 0,
            route_blob: Vec::new(),
        }),
        DirectBody::StatusResponse(StatusResponse {
            target_pubkey: "ef".repeat(32),
            status: s("away"),
            status_message: Some("x".repeat(rekindle_types::key_format::MAX_STATUS_LEN + 1)),
            last_seen: 0,
            route_blob: Vec::new(),
        }),
        DirectBody::RelayEnvelope(RelayEnvelope {
            target_pubkey: "AB".repeat(32),
            inner_payload: Vec::new(),
        }),
    ];
    for body in refused {
        assert!(
            matches!(
                DirectBody::decode(body.type_id(), &body.encode().unwrap()),
                Err(CodecError::Deserialization(_))
            ),
            "{body:?}"
        );
    }
    // At the bounds, in 4-byte characters, with an emoji joiner: accepted.
    let accepted = request(widest(max_name), widest(max_note), dht_key());
    assert_eq!(
        DirectBody::decode(accepted.type_id(), &accepted.encode().unwrap()).as_ref(),
        Ok(&accepted)
    );
    let family = DirectBody::DmText(DmText {
        client_id: [1; 16],
        body: s("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}"),
        reply_to: None,
        expire_seconds: 0,
    });
    assert_eq!(
        DirectBody::decode(DmTypeId::DmText, &family.encode().unwrap()).as_ref(),
        Ok(&family)
    );
}
