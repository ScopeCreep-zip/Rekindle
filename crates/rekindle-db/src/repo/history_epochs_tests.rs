use rekindle_types::hybrid_time::HybridTime;

use super::*;
use crate::repo::fixture::{self, OWNER};

fn cursor(epoch: u64) -> HistoryCursor {
    HistoryCursor {
        epoch: Epoch::restored(epoch),
        place: HistoryPlace {
            time: HybridTime::unordered(5),
            author: "bob".into(),
            stream_place: None,
            row: 1,
        },
    }
}

#[test]
fn a_cursor_from_an_earlier_unlock_is_served_in_the_epoch_of_this_one() {
    let conn = fixture::conn();
    begin(&conn, OWNER, Epoch::restored(10)).unwrap();
    begin(&conn, OWNER, Epoch::restored(20)).unwrap();
    assert_eq!(
        open(&conn, OWNER, None).unwrap(),
        Some(OpenPage {
            epoch: Epoch::restored(20),
            before: None
        })
    );
    assert_eq!(
        open(&conn, OWNER, Some(cursor(10))).unwrap(),
        Some(OpenPage {
            epoch: Epoch::restored(20),
            before: Some(cursor(10).place)
        })
    );
}

#[test]
fn a_cursor_from_an_epoch_this_store_never_gave_out_is_refused() {
    let conn = fixture::conn();
    begin(&conn, OWNER, Epoch::restored(10)).unwrap();
    for unknown in [9, 11, u64::MAX] {
        assert_eq!(open(&conn, OWNER, Some(cursor(unknown))).unwrap(), None);
    }
}

#[test]
fn an_epoch_is_begun_once_and_a_page_needs_one() {
    let conn = fixture::conn();
    open(&conn, OWNER, None).unwrap_err();
    begin(&conn, OWNER, Epoch::restored(10)).unwrap();
    begin(&conn, OWNER, Epoch::restored(10)).unwrap_err();
}
