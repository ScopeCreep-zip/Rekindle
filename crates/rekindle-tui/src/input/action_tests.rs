use std::collections::HashSet;

use super::{Action, Selected, Snapshot};

#[test]
fn a_name_reads_back_to_its_action_and_to_no_other() {
    let names: HashSet<&str> = Action::ALL.iter().map(|action| action.name()).collect();
    assert_eq!(names.len(), Action::ALL.len());
    for action in Action::ALL {
        assert_eq!(Action::from_name(action.name()), Some(*action));
    }
}

#[test]
fn a_message_action_says_why_it_cannot_run() {
    let nothing = Snapshot::default();
    assert_eq!(
        Action::Edit.refusal(&nothing),
        Some("No message is selected")
    );
    let theirs = Snapshot {
        selected: Some(Selected {
            sent: true,
            has_text: true,
            ..Selected::default()
        }),
        ..nothing
    };
    assert_eq!(
        Action::Edit.refusal(&theirs),
        Some("Only its author can change it")
    );
    assert_eq!(Action::Copy.refusal(&theirs), None);
}
