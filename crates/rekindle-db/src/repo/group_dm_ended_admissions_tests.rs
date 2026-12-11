use super::*;
use crate::repo::fixture::{self, OWNER};
use crate::repo::group_dms::{self, GroupDmRow};

const G: &str = "0123456789abcdef0123456789abcdef";

fn held(conn: &Connection) {
    group_dms::insert(
        conn,
        OWNER,
        &GroupDmRow {
            group_id: G.to_string(),
            name: "raid night".to_string(),
            roster: Vec::new(),
            epoch: 0,
            created_at: 5,
            origin_peer: None,
            favourite: false,
        },
    )
    .unwrap();
}

#[test]
fn ended_generations_are_kept_per_member_and_go_with_the_group() {
    let conn = fixture::conn();
    held(&conn);
    let (cat, dan) = ("c".repeat(64), "d".repeat(64));
    end(&conn, OWNER, G, &cat, &[0; 16]).unwrap();
    end(&conn, OWNER, G, &cat, &[0; 16]).unwrap();
    end(&conn, OWNER, G, &cat, &[5; 16]).unwrap();
    assert_eq!(of(&conn, OWNER, G, &cat).unwrap(), vec![[0; 16], [5; 16]]);
    assert_eq!(of(&conn, OWNER, G, &dan).unwrap(), Vec::<[u8; 16]>::new());
    group_dms::end(&conn, OWNER, G).unwrap();
    assert!(
        of(&conn, OWNER, G, &cat).unwrap().is_empty(),
        "gone with the group"
    );
}

#[test]
fn an_ended_generation_needs_its_group() {
    let conn = fixture::conn();
    assert!(end(&conn, OWNER, G, &"c".repeat(64), &[0; 16]).is_err());
}
