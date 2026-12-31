use super::*;

fn dm(messages: usize) -> ReadingRequest {
    let author = "a".repeat(64);
    ReadingRequest::from(MarkRead {
        conversation: ConversationRef::dm(&author),
        seen: Seen::Messages(vec![
            MessageRef {
                author,
                message_id: "m1".into(),
            };
            messages
        ]),
    })
}

#[test]
fn a_mark_names_at_least_one_message_and_no_more_than_a_batch() {
    assert!(check(&dm(1)).is_ok());
    assert!(check(&dm(MAX_SEEN)).is_ok());
    assert!(check(&dm(0)).is_err(), "it would say nothing");
    assert!(check(&dm(MAX_SEEN + 1)).is_err());
}

#[test]
fn a_message_is_named_by_an_author_and_an_id() {
    let of = |author: &str, message_id: &str| {
        ReadingRequest::from(MarkUnread {
            conversation: ConversationRef::group(&"0".repeat(32)),
            from: MessageRef {
                author: author.into(),
                message_id: message_id.into(),
            },
        })
    };
    let author = "b".repeat(64);
    assert!(check(&of(&author, "m1")).is_ok());
    assert!(check(&of("bob", "m1")).is_err());
    assert!(check(&of(&author, "")).is_err());
}
