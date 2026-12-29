use rekindle_types::intent::{IntentKind, Reversibility};

use super::{reversibility, words};

#[test]
fn a_kind_reads_as_words() {
    assert_eq!(words(&IntentKind::SetMute), "set mute");
    assert_eq!(
        reversibility(Reversibility::ReversibleByInverse(IntentKind::SetMute)),
        "It can be reversed: set mute"
    );
}
