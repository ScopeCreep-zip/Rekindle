use super::{announce_reply, PreparedThreadReply};
use crate::error::ChannelError;
use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::message::SendState;

#[test]
fn a_reply_the_mesh_was_not_told_of_is_still_queued() {
    let prepared = PreparedThreadReply {
        thread_id: "0123456789abcdef0123456789abcdef".into(),
        message_id: "tmsg_0123456789abcdef0123456789abcdef".into(),
        sender_pseudonym: "author".into(),
        time: rekindle_types::hybrid_time::HybridTime {
            wall_ms: 42_000,
            tick: 0,
        },
    };
    let place = StreamPlace {
        epoch: Epoch::restored(3),
        seq: 8,
    };
    let sent = announce_reply(prepared, place, |_| {
        Err(ChannelError::Adapter("mesh unavailable".into()))
    });
    assert_eq!(sent.send_state, SendState::Queued);
    assert_eq!(sent.stream_place, place, "the place the commit gave it");
}
