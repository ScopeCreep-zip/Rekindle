//! A held action in words, for every terminal frontend. The Host decides what
//! is reviewed, which facts it states and which proof it takes.

use rekindle_types::intent::{Fact, IntentReview, Notifies, Reversibility};

use crate::fmt::abbreviate_key;

/// What is about to happen: "remove friend alice (a1b2 c3d4)".
#[must_use]
pub fn title(review: &IntentReview) -> String {
    format!("{} {}", words(&review.kind), review.subject.label())
}

/// Everything the review states, a sentence each: the facts, what makes this
/// case worse than usual, whether it can be undone and who learns of it.
#[must_use]
pub fn statements(review: &IntentReview) -> Vec<String> {
    let mut said: Vec<String> = review.facts.iter().map(fact).collect();
    said.extend(
        review
            .escalations
            .iter()
            .map(|escalation| format!("Note: {}", words(escalation))),
    );
    said.push(reversibility(review.reversibility));
    said.push(match review.notifies {
        Notifies::Nobody => "Nobody is told".to_owned(),
        Notifies::Subject => "They are told".to_owned(),
        Notifies::Members(1) => "One member is told".to_owned(),
        Notifies::Members(count) => format!("{count} members are told"),
    });
    said
}

/// Whether an action can be taken back.
#[must_use]
pub fn reversibility(reversibility: Reversibility) -> String {
    match reversibility {
        Reversibility::Undoable => "It can be undone right after".to_owned(),
        Reversibility::ReversibleByInverse(kind) => {
            format!("It can be reversed: {}", words(&kind))
        }
        Reversibility::NeedsOthers => "Reversing it needs someone else".to_owned(),
        Reversibility::Never => "It cannot be undone".to_owned(),
        Reversibility::NeverBecause(why) => format!("It cannot be undone: {}", words(&why)),
    }
}

fn fact(fact: &Fact) -> String {
    let names = |keys: &[String]| {
        let names: Vec<String> = keys.iter().map(|key| abbreviate_key(key)).collect();
        names.join(", ")
    };
    match fact {
        Fact::SubjectNotTold => "They are not told".to_owned(),
        Fact::PendingMessagesDropped => "Their pending messages are dropped".to_owned(),
        Fact::SessionDeleted => "Your secure session with them is deleted".to_owned(),
        Fact::SessionKeptUntilReplaced => {
            "Your secure session stays until they answer and a new one replaces it".to_owned()
        }
        Fact::UnopenedMessagesLost => {
            "Messages that could not be opened are lost unless they send them again".to_owned()
        }
        Fact::Fingerprint { fingerprint } => format!("Key fingerprint: {fingerprint}"),
        Fact::SafetyNumber { safety_number } => format!("Safety number: {safety_number}"),
        Fact::SafetyNumberChanged {
            old_safety_number,
            new_safety_number,
        } => format!("Safety number changes from {old_safety_number} to {new_safety_number}"),
        Fact::KeyChanged {
            old_fingerprint,
            new_fingerprint,
        } => format!("Their key changes from {old_fingerprint} to {new_fingerprint}"),
        Fact::MembersAffected { count: 1 } => "One member is affected".to_owned(),
        Fact::MembersAffected { count } => format!("{count} members are affected"),
        Fact::DeviceReEnrolment { statement, .. } => statement.clone(),
        Fact::MessagesDeleted { count: 1 } => "One message is deleted for members".to_owned(),
        Fact::MessagesDeleted { count } => format!("{count} messages are deleted for members"),
        Fact::PresenceVisible => "They can see when you are here, and reach you".to_owned(),
        Fact::IpAddressLeaves { to } => format!("Your IP address goes to {}", words(to)),
        Fact::RejoinNeedsInvite => "Joining again needs a new invite".to_owned(),
        Fact::NewCreatorSet { creators } => {
            format!("Creators who continue: {}", names(creators))
        }
        Fact::CreatorsLeave { creators } => {
            format!("Creators who do not continue: {}", names(creators))
        }
        Fact::NoHistoryCopied => {
            "No history is copied. The old community stays readable".to_owned()
        }
        Fact::SuccessorLinked { signer } => {
            format!(
                "Signed by {}, and linked from both sides",
                abbreviate_key(signer)
            )
        }
        Fact::TransferLinksMissing { creators } => {
            format!("Waiting for these creators: {}", names(creators))
        }
        Fact::AskedByAgent { name } => {
            format!("You did not ask for this. The automation \"{name}\" did")
        }
    }
}

/// The name of a variant as words: `RemoveFriend` is "remove friend".
#[must_use]
pub fn words(value: &impl std::fmt::Debug) -> String {
    let mut words = String::new();
    let mut before = ' ';
    for character in format!("{value:?}").chars() {
        if character.is_ascii_uppercase() && before.is_ascii_lowercase() {
            words.push(' ');
        }
        words.push(character.to_ascii_lowercase());
        before = character;
    }
    words
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
