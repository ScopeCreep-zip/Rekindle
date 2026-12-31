use serde::Deserialize;

use super::*;
use crate::repo::fixture::{self, OWNER};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    panes: u8,
}

fn put(conn: &Connection, session_id: &str, panes: u8, at: u64, closed_at: Option<u64>) {
    let new = NewCopy {
        session_id,
        revision: u64::from(panes),
        state: &State { panes },
        closed_at,
    };
    save(conn, OWNER, &new, at).unwrap();
}

fn stored(conn: &Connection) -> Vec<Stored<State>> {
    all(conn, OWNER).unwrap()
}

fn damage(conn: &Connection, generation: i64) {
    let changed = conn
        .execute(
            "UPDATE workspaces SET state_json = '{\"panes\":' WHERE generation = ?1",
            [generation],
        )
        .unwrap();
    assert_eq!(changed, 1);
}

#[test]
fn a_damaged_copy_gives_back_the_one_before_it_and_says_so() {
    let conn = fixture::conn();
    put(&conn, "main", 1, 10, None);
    put(&conn, "main", 2, 20, None);
    let loaded = |panes, recovered| {
        Some(Loaded {
            state: State { panes },
            recovered,
        })
    };
    assert_eq!(stored(&conn)[0].loaded, loaded(2, false));
    damage(&conn, CURRENT);
    assert_eq!(stored(&conn)[0].loaded, loaded(1, true));
    damage(&conn, PREVIOUS);
    assert_eq!(stored(&conn)[0].loaded, None, "listed, and not readable");
    remove(&conn, OWNER, "main").unwrap();
    assert_eq!(stored(&conn), Vec::new());
}

#[test]
fn saving_over_a_damaged_copy_keeps_the_good_one_before_it() {
    let conn = fixture::conn();
    put(&conn, "main", 1, 10, None);
    put(&conn, "main", 2, 20, None);
    damage(&conn, CURRENT);
    put(&conn, "main", 3, 30, None);
    damage(&conn, CURRENT);
    let state = stored(&conn).remove(0).loaded.unwrap().state;
    assert_eq!(
        state,
        State { panes: 1 },
        "never replaced by the damaged one"
    );
}

#[test]
fn sessions_are_listed_in_the_order_they_were_made() {
    let conn = fixture::conn();
    put(&conn, "z", 1, 10, None);
    put(&conn, "a", 1, 20, None);
    put(&conn, "z", 2, 30, None);
    let ids: Vec<_> = stored(&conn).into_iter().map(|s| s.session_id).collect();
    assert_eq!(ids, ["z", "a"]);
}

#[test]
fn a_deleted_session_can_be_opened_again_until_it_is_forgotten() {
    let conn = fixture::conn();
    put(&conn, "main", 1, 10, None);
    put(&conn, "main", 1, 50, Some(50));
    forget_closed(&conn, OWNER, 50).unwrap();
    assert_eq!(stored(&conn)[0].closed_at, Some(50));

    put(&conn, "main", 1, 60, None);
    forget_closed(&conn, OWNER, 100).unwrap();
    assert_eq!(stored(&conn)[0].closed_at, None, "open again, so it stays");

    put(&conn, "main", 1, 70, Some(70));
    forget_closed(&conn, OWNER, 71).unwrap();
    assert_eq!(stored(&conn), Vec::new());
}
