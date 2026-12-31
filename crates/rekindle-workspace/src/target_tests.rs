use super::*;
use crate::fixture::{channel, community, thread};

#[test]
fn an_id_in_another_form_is_refused() {
    for text in ["", "general", "VLD0:short"] {
        assert!(Community::try_from(text.to_owned()).is_err(), "{text:?}");
    }
    // The form `rekindle_channel::threads` gives a new thread.
    assert!(Thread::try_from("4".repeat(32)).is_ok());
    assert!(Thread::try_from(format!("thr_{}", "4".repeat(32))).is_err());
    assert!(Channel::try_from("G".repeat(32)).is_err(), "not hex");
}

#[test]
fn a_damaged_id_is_refused_when_read() {
    assert!(serde_json::from_str::<Channel>(r#""general""#).is_err());
}

#[test]
fn an_id_never_prints_itself() {
    let target = Target::Channel {
        community: community('a'),
        channel: channel('1'),
    };
    let printed = format!("{target:?}");
    assert!(!printed.contains("VLD0"), "{printed}");
    assert!(!printed.contains("1111"), "{printed}");
}

#[test]
fn a_voice_room_shares_its_channel_text() {
    let (community, channel) = (community('a'), channel('1'));
    let voice = Target::Voice {
        community: community.clone(),
        channel: channel.clone(),
    };
    let text = Target::Channel { community, channel };
    assert_eq!(voice.conversation(), text.conversation());
}

#[test]
fn a_thread_belongs_to_its_community_tab() {
    let target = Target::Thread {
        community: community('a'),
        thread: thread('4'),
    };
    assert_eq!(target.tab(), TabKey::Community(community('a')));
    assert_eq!(Target::Threads.tab(), TabKey::Home);
}
