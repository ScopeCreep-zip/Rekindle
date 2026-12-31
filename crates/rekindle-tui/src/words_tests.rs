use std::collections::HashSet;

use super::{Act, Moment};

const ACTS: [Act; 7] = [
    Act::Send,
    Act::OpenLink,
    Act::Copy,
    Act::JoinVoice,
    Act::LeaveVoice,
    Act::Unlock,
    Act::Other,
];

const MOMENTS: [Moment; 5] = [
    Moment::UnderWay,
    Moment::Worked,
    Moment::Refused,
    Moment::BrokeOff,
    Moment::NotKnown,
];

#[test]
fn every_act_has_its_own_words_for_each_of_the_five_moments() {
    for act in ACTS {
        let said: HashSet<&str> = MOMENTS.iter().map(|moment| act.at(*moment)).collect();
        assert_eq!(said.len(), 5, "{act:?} says one thing twice: {said:?}");
        for sentence in said {
            assert!(!sentence.ends_with('.'), "{sentence:?} is a line");
            assert!(
                sentence.starts_with(char::is_uppercase),
                "{sentence:?} begins a line"
            );
        }
    }
}

#[test]
fn not_knowing_is_never_said_as_done_or_refused() {
    for act in ACTS {
        let unsure = act.at(Moment::NotKnown);
        assert!(unsure.starts_with("It is not known whether"), "{unsure:?}");
    }
}
