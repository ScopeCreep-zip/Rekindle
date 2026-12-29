//! An author's edit or delete that arrives before its message waits in
//! the bounded cache (plan E3.3 E5) and applies, re-validated, when the
//! message lands.

use rekindle_codec::community::channel_record::{
    ChannelDelete, ChannelMessage, ChannelRecordEntry,
};
use rekindle_secrets::channel_body::{encrypt_channel_body, BodyPosition};

use super::channel_change_tests::{
    apply, at_ms, edit, reader, reload, Numbered, AUTHOR, EDIT_CHANNEL, TEXT_KEY,
};
use crate::host::adapters::channel::ingest::{Ingested, ReceivedAt, ReceivedPost};
use crate::host::adapters::channel::HostChannel;
use crate::host::test_fixtures::in_stream;
use crate::host::Host;

/// `AUTHOR`'s post `message_id` with `body`, number `seq` of its stream and
/// of its chain, sealed under the held key, as an outbox read hands it on.
/// The one received post every Host test of `EDIT_CHANNEL` builds.
pub(super) fn post(message_id: &str, seq: u64, body: &str) -> ReceivedPost {
    let stream_place = in_stream(seq);
    let at = BodyPosition {
        anchor: "c1",
        channel_id: EDIT_CHANNEL,
        author: &AUTHOR.0,
        stream_place,
    };
    ReceivedPost {
        community_id: "c1".into(),
        channel_id: EDIT_CHANNEL.into(),
        at: ReceivedAt::Outbox {
            stream_place,
            departure_head: None,
            member_record: "member-record".to_owned(),
            chain_seq: seq,
        },
        time: at_ms(2_000 + seq),
        message: ChannelMessage {
            sender_pseudonym: hex::encode(AUTHOR.0),
            ciphertext: encrypt_channel_body(&TEXT_KEY, at, body.as_bytes()).unwrap(),
            mek_generation: 1,
            reply_to: None,
            revives: None,
            message_id: Some(message_id.into()),
            attachment: None,
            flags: 0,
            mentioned_pseudonyms: Vec::new(),
            mentioned_roles: Vec::new(),
        },
        forwarded_from_author: None,
        broadcast_of: None,
    }
}

fn retarget((seq, entry): Numbered, message_id: &str) -> Numbered {
    let entry = match entry {
        ChannelRecordEntry::Edit(mut e) => {
            e.message_id = message_id.into();
            ChannelRecordEntry::Edit(e)
        }
        other => other,
    };
    (seq, entry)
}

async fn land(host: &Host, message_id: &str, body: &str) {
    let ingested = HostChannel::new(&host.ctx)
        .ingest(post(message_id, 1, body))
        .await
        .unwrap();
    assert!(matches!(ingested, Ingested::Stored { .. }), "{ingested:?}");
}

#[tokio::test]
async fn an_edit_before_its_message_applies_once_the_message_lands() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = reader(&dir).await;
    apply(&host, &AUTHOR, &[retarget(edit("edited early", 7), "m2")]).await;
    assert_eq!(reload(&host, &owner).await.len(), 1, "nothing to edit yet");

    land(&host, "m2", "original").await;

    assert_eq!(
        reload(&host, &owner).await,
        [("first".into(), None), ("edited early".into(), Some(5_007))],
        "the held edit applied when its message landed"
    );
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_delete_before_its_message_applies_once_the_message_lands() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = reader(&dir).await;
    let delete = (
        8,
        ChannelRecordEntry::Delete(ChannelDelete {
            message_id: "m2".into(),
        }),
    );
    apply(
        &host,
        &AUTHOR,
        &[retarget(edit("edited early", 7), "m2"), delete],
    )
    .await;

    land(&host, "m2", "original").await;

    assert_eq!(
        reload(&host, &owner).await,
        [("first".into(), None)],
        "delete wins over the held edit: the message is deleted for members"
    );
    host.shutdown().await.unwrap();
}
