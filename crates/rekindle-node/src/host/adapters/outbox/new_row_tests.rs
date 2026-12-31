use rekindle_outbox::StreamKind;
use rekindle_types::hybrid_time::TimeScope;

use super::time_scope;

/// A stream whose numbers are sent belongs to one conversation's time, also
/// when the community's id holds a colon; the others have no epoch.
#[test]
fn a_stream_is_numbered_in_its_conversations_time() {
    assert_eq!(
        time_scope(StreamKind::Dm, "dm:bob"),
        Some(TimeScope::Dm("bob".into()))
    );
    assert_eq!(
        time_scope(StreamKind::GroupDm, "group_dm:crew"),
        Some(TimeScope::GroupDm("crew".into()))
    );
    assert_eq!(
        time_scope(StreamKind::ChannelPost, "channel_post:VLD0:anchor:c1"),
        Some(TimeScope::Community("VLD0:anchor".into()))
    );
    assert_eq!(
        time_scope(StreamKind::FriendHandshake, "friend_handshake:bob"),
        None
    );
}
