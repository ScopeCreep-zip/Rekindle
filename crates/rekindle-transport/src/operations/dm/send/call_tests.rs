use super::{answer_of, CallAnswer};
use crate::operations::direct::{NAK, RETRY_LATER};

#[test]
fn a_reply_is_classified_without_a_refresh() {
    assert!(matches!(answer_of(Vec::new()), CallAnswer::Receipt));
    assert!(matches!(answer_of(NAK.to_vec()), CallAnswer::Refused));
    assert!(matches!(
        answer_of(RETRY_LATER.to_vec()),
        CallAnswer::RetryLater
    ));
    assert!(matches!(answer_of(vec![9, 9, 9]), CallAnswer::Reply(r) if r == [9, 9, 9]));
}
