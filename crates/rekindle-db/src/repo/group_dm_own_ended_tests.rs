use super::*;
use crate::repo::fixture::{self, OWNER};

const DAY_MS: i64 = 86_400_000;

fn max_age_ms() -> i64 {
    i64::try_from(OWN_ENDED_MAX_AGE.as_millis()).unwrap()
}

#[test]
fn an_ended_admission_is_kept_for_its_age_and_then_goes() {
    let conn = fixture::conn();
    let (a, b) = ([1; 32], [2; 32]);
    end(&conn, OWNER, &a, DAY_MS).unwrap();
    assert!(is_ended(&conn, OWNER, &a, DAY_MS).unwrap());
    assert!(
        !is_ended(&conn, OWNER, &b, DAY_MS).unwrap(),
        "only the digest recorded"
    );
    assert!(is_ended(&conn, OWNER, &a, DAY_MS + max_age_ms()).unwrap());
    assert!(
        !is_ended(&conn, OWNER, &a, DAY_MS + max_age_ms() + 1).unwrap(),
        "past its age it no longer counts"
    );
    end(&conn, OWNER, &b, DAY_MS + max_age_ms() + 1).unwrap();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM group_dm_own_ended", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 1, "the next end drops the row past its age");
}

#[test]
fn ending_it_again_restarts_its_age() {
    let conn = fixture::conn();
    let a = [1; 32];
    end(&conn, OWNER, &a, DAY_MS).unwrap();
    end(&conn, OWNER, &a, DAY_MS * 5).unwrap();
    assert!(is_ended(&conn, OWNER, &a, DAY_MS * 5 + max_age_ms()).unwrap());
}
