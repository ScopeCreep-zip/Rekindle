use super::*;
use crate::repo::fixture::{self, OWNER};

fn at(wall_ms: u64, tick: u32) -> HybridTime {
    HybridTime { wall_ms, tick }
}

fn floor(time: HybridTime, epoch: Option<u64>) -> Floor {
    Floor {
        time,
        epoch: epoch.map(Epoch::restored),
    }
}

#[test]
fn a_floor_only_rises_whatever_order_messages_are_stored_in() {
    let conn = fixture::conn();
    let scope = TimeScope::Community("c".into());
    for (time, expected) in [
        (at(10, 5), at(10, 5)),
        (at(10, 4), at(10, 5)),
        (at(9, 99), at(10, 5)),
        (at(10, 6), at(10, 6)),
        (at(11, 0), at(11, 0)),
    ] {
        raise(&conn, OWNER, &scope, time).unwrap();
        assert_eq!(
            all(&conn, OWNER).unwrap(),
            [(scope.clone(), floor(expected, None))],
            "{time:?}"
        );
    }
}

#[test]
fn an_epoch_is_kept_while_times_rise_and_never_moves_back() {
    let conn = fixture::conn();
    let scope = TimeScope::Dm("p".into());
    let stored = || all(&conn, OWNER).unwrap();
    let begin = |time, epoch| begin_epoch(&conn, OWNER, &scope, time, Epoch::restored(epoch));

    begin(at(10, 0), 10).unwrap();
    assert_eq!(stored(), [(scope.clone(), floor(at(10, 0), Some(10)))]);
    raise(&conn, OWNER, &scope, at(12, 0)).unwrap();
    assert_eq!(stored(), [(scope.clone(), floor(at(12, 0), Some(10)))]);
    begin(at(11, 0), 9).unwrap();
    assert_eq!(stored(), [(scope.clone(), floor(at(12, 0), Some(10)))]);
    begin(at(12, 1), 12).unwrap();
    assert_eq!(stored(), [(scope.clone(), floor(at(12, 1), Some(12)))]);
}

#[test]
fn an_epoch_goes_with_the_transaction_of_what_it_begins() {
    let conn = fixture::conn();
    let scope = TimeScope::Dm("p".into());
    let tx = conn.unchecked_transaction().unwrap();
    begin_epoch(&tx, OWNER, &scope, at(10, 0), Epoch::restored(10)).unwrap();
    tx.rollback().unwrap();
    assert_eq!(all(&conn, OWNER).unwrap(), Vec::new());
}

#[test]
fn scopes_of_one_name_and_different_kinds_are_apart() {
    let conn = fixture::conn();
    let expected = [
        (TimeScope::Community("same".into()), floor(at(1, 0), None)),
        (TimeScope::Dm("same".into()), floor(at(2, 0), None)),
        (TimeScope::GroupDm("same".into()), floor(at(3, 0), None)),
        (TimeScope::Host, floor(at(4, 0), None)),
    ];
    for (scope, floor) in &expected {
        raise(&conn, OWNER, scope, floor.time).unwrap();
    }
    assert_eq!(all(&conn, OWNER).unwrap(), expected);
}

#[test]
fn a_time_too_large_for_a_row_is_an_error() {
    let conn = fixture::conn();
    raise(&conn, OWNER, &TimeScope::Dm("p".into()), at(u64::MAX, 0)).unwrap_err();
    assert_eq!(all(&conn, OWNER).unwrap(), Vec::new());
}
