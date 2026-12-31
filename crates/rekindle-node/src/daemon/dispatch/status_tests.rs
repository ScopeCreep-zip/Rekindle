use rekindle_types::display::CheckStatus;

use super::*;

/// A fair connection is attached. It was reported as no network at all, its
/// name missing from a list of names.
#[test]
fn only_a_node_that_is_not_attached_fails_the_attachment_check() {
    for raw in 0..=8 {
        let state = AttachmentState::from_u8(raw);
        let check = attachment_check(state);
        assert_eq!(check.value, state.as_str());
        assert_eq!(
            check.status == CheckStatus::Fail,
            !state.is_attached(),
            "{state}"
        );
    }
}
