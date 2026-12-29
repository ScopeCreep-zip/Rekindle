//! `TypingEvent` samples, in each kind of conversation that tells of typing.

use rekindle_types::subscription_events::{ConversationRef, SubscriptionEvent, TypingEvent};

use crate::workspace::conversation_name;
use crate::{channel, community, pk, Sample};

pub const NAMES: &[&str] = &["started", "stopped"];

pub const NESTED: &[&str] = &[
    "ConversationRef.channel",
    "ConversationRef.dm",
    "ConversationRef.groupDm",
];

pub fn variant_name(e: &TypingEvent) -> &'static str {
    match e {
        TypingEvent::Started { .. } => "started",
        TypingEvent::Stopped { .. } => "stopped",
    }
}

pub fn nested_names(e: &TypingEvent) -> Vec<&'static str> {
    vec![conversation_name(e.context())]
}

fn ev(name: &str, e: TypingEvent) -> Sample {
    (format!("typing.{name}"), SubscriptionEvent::Typing(e))
}

fn in_channel() -> ConversationRef {
    ConversationRef::channel(&community(), &channel())
}

fn in_dm() -> ConversationRef {
    ConversationRef::dm(&pk('b'))
}

pub fn samples() -> Vec<Sample> {
    vec![
        ev(
            "started.groupDm",
            TypingEvent::Started {
                context: ConversationRef::group(&"6d".repeat(16)),
                who: pk('c'),
                name: "Carol".into(),
            },
        ),
        ev(
            "started.channel",
            TypingEvent::Started {
                context: in_channel(),
                who: pk('a'),
                name: "Ann".into(),
            },
        ),
        ev(
            "started.dm",
            TypingEvent::Started {
                context: in_dm(),
                who: pk('b'),
                name: "Bob".into(),
            },
        ),
        ev(
            "stopped.channel",
            TypingEvent::Stopped {
                context: in_channel(),
                who: pk('a'),
            },
        ),
        ev(
            "stopped.dm",
            TypingEvent::Stopped {
                context: in_dm(),
                who: pk('b'),
            },
        ),
    ]
}
