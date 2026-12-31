use rekindle_types::draft::Draft;
use rekindle_types::subscription_events::ConversationRef;

use super::{emoji, offers, token, Kind};
use crate::store::Store;

/// `text` with the caret where `|` stands.
fn written(text: &str) -> Draft {
    let (before, after) = text.split_once('|').expect("a caret");
    Draft {
        caret: u32::try_from(before.chars().count()).expect("a short text"),
        text: [before, after].concat(),
        reply_to: None,
    }
}

#[test]
fn a_word_is_completed_only_after_a_sign_that_begins_it() {
    for (text, expected) in [
        ("@|", Some((Kind::Member, 0, ""))),
        ("hello @bo|", Some((Kind::Member, 6, "bo"))),
        ("hello @bo| there", Some((Kind::Member, 6, "bo"))),
        ("(#gen|", Some((Kind::Channel, 1, "gen"))),
        ("é :tad|", Some((Kind::Emoji, 3, "tad"))),
        (":+1|", Some((Kind::Emoji, 0, "+1"))),
        // One letter is not yet a name of an emoji.
        ("so :t|", None),
        // Words that only hold a sign.
        ("ann@example|", None),
        ("at 10:30|", None),
        ("C#|", None),
        // The word is over.
        ("@bob |", None),
        ("|", None),
    ] {
        let found = token(&written(text));
        let found = found
            .as_ref()
            .map(|token| (token.kind, token.start, token.word.as_str()));
        assert_eq!(found, expected, "{text}");
    }
}

#[test]
fn an_emoji_whose_name_begins_with_the_word_comes_first_and_the_list_is_short() {
    let of = ConversationRef::dm("someone");
    let token = token(&written(":tada|")).expect("a word");
    let found = offers(&token, &of, &Store::default());
    assert_eq!(found.first().map(|offer| offer.text.as_str()), Some("🎉 "));
    let token = super::token(&written(":he|")).expect("a word");
    assert!(offers(&token, &of, &Store::default()).len() <= super::MOST_OFFERS);
}

/// A mention means something in a community alone: nobody is told of one in
/// a direct conversation, so none is offered there.
#[test]
fn nobody_is_offered_where_a_mention_reaches_nobody() {
    let token = token(&written("@b|")).expect("a word");
    let found = offers(&token, &ConversationRef::dm("someone"), &Store::default());
    assert!(found.is_empty());
}

#[test]
fn a_reaction_is_given_by_name_or_as_it_is() {
    assert_eq!(emoji(":tada:"), Some("🎉"));
    assert_eq!(emoji("tada"), Some("🎉"));
    assert_eq!(emoji("🎉"), None);
}
