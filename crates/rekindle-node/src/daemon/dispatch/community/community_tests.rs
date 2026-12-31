use rekindle_channel::ChannelError;
use rekindle_ipc::protocol::community::channels::ChannelCreate;
use rekindle_ipc::protocol::Handle as _;

use super::Communities;
use crate::host::adapters::channel::refusal;
use crate::host::test_fixtures::{
    create_ann, load_membership, offline_host, seed_registry_community,
};

fn channel(category: Option<&str>, parent_voice_channel: Option<&str>) -> ChannelCreate {
    ChannelCreate {
        community: "c1".into(),
        name: "general".into(),
        kind: "text".into(),
        category: category.map(Into::into),
        topic: None,
        slowmode_seconds: 0,
        parent_voice_channel: parent_voice_channel.map(Into::into),
    }
}

/// An id that is none is refused. It was dropped, and the channel was made
/// outside the category it was asked for in.
#[tokio::test]
async fn a_channel_is_not_made_beside_an_id_that_is_none() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let ann = create_ann(&host).await;
    seed_registry_community(&host, &ann.public_key).await;
    load_membership(&host);
    let community = Communities::of(&host.ctx);
    for request in [channel(Some("lobby"), None), channel(None, Some("lobby"))] {
        let refused = community.handle(request).await.expect_err("it is refused");
        assert_eq!(refused.code, 400, "{refused:?}");
    }
}

/// What the user is told of a channel error names no record, and a body that
/// is too large is the same refusal wherever it is sent.
#[test]
fn a_channel_refusal_names_no_record() {
    let id = "VLD0:record";
    for (error, code) in [
        (ChannelError::ChannelNotFound(id.into()), 404),
        (ChannelError::CommunityNotFound(id.into()), 404),
        (ChannelError::PseudonymKeyMissing(id.into()), 500),
        (
            ChannelError::MekMissing {
                community: id.into(),
                channel: id.into(),
            },
            500,
        ),
        (ChannelError::BodyTooLarge { size: 2, max: 1 }, 413),
        (ChannelError::SlowmodeActive { wait_ms: 1_500 }, 429),
        (ChannelError::ForumChannel, 400),
    ] {
        let refused = refusal(&error, "send");
        assert_eq!(refused.code, code, "{error:?}");
        assert!(!refused.message.contains(id), "{}", refused.message);
    }
}
