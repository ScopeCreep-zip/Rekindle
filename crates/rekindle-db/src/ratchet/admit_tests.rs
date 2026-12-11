//! The admission gate on an accepted init (defect 83, review of #124
//! limits (a) and (b)): over an established session, only a message the
//! gate defers is deferred, every other init is still refused (ruling
//! Q1); a deferral stores, consumes and records nothing, so a later copy
//! of the same init is accepted once the gate admits it.

use rekindle_crypto::signal::PreKeyInit;

use super::super::tests::{initiate, AD_EXTRA};
use super::*;
use crate::test_support::Party;

fn gate(admits: bool) -> Admit {
    Box::new(move |_: &[u8]| admits)
}

async fn accept(
    bob: &Party,
    alice: &Party,
    init: PreKeyInit,
    admit: Option<Admit>,
) -> Result<Accepted, RatchetError> {
    accept_init(
        &bob.db,
        &bob.local,
        &alice.address(),
        init,
        Reinitiation::Refused,
        AD_EXTRA,
        1,
        admit,
    )
    .await
}

/// Bob's stored records and recorded plaintexts, to compare across a
/// refusal or a deferral.
async fn state(bob: &Party) -> (Vec<Vec<u8>>, i64) {
    let records = bob
        .db
        .call(|c| {
            let mut stmt =
                c.prepare("SELECT record FROM ratchet_sessions ORDER BY peer_identity")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<Result<Vec<Vec<u8>>, _>>()
        })
        .await
        .unwrap();
    (records, bob.count("unprocessed").await)
}

/// Bob holds an established session with Alice; Alice sends a fresh init
/// that does not lose a crossing against it (a losing one is archived,
/// Sesame §3, and is no refusal case).
async fn established_then_fresh_init() -> (Party, Party, PreKeyInit) {
    let (alice, bob) = (Party::new(1), Party::new(2));
    let first = initiate(&alice, &bob, b"first").await;
    let active = first.base_key;
    accept(&bob, &alice, first, None).await.unwrap();
    loop {
        let fresh = initiate(&alice, &bob, b"fresh").await;
        if fresh.base_key > active {
            return (alice, bob, fresh);
        }
    }
}

/// Limit (a): over an established session the gate turns a refusal into
/// a deferral only when it defers the message; with no gate, or a gate
/// that admits it (a generation our roster shows), ruling Q1 still holds.
#[tokio::test]
async fn over_an_established_session_only_a_deferred_message_is_deferred() {
    let (alice, bob, fresh) = established_then_fresh_init().await;
    let before = state(&bob).await;
    for (admit, what) in [(None, "no gate"), (Some(gate(true)), "an admitting gate")] {
        let refused = accept(&bob, &alice, fresh.clone(), admit).await;
        assert!(
            matches!(refused, Err(RatchetError::EstablishedSession)),
            "{what}: refused (ruling Q1), got {refused:?}"
        );
        assert_eq!(state(&bob).await, before, "{what}: nothing changed");
    }
    let deferred = accept(&bob, &alice, fresh, Some(gate(false))).await;
    assert!(
        matches!(deferred, Err(RatchetError::Deferred)),
        "{deferred:?}"
    );
    assert_eq!(state(&bob).await, before, "a deferral changes nothing");
}

/// Limit (b): a deferral holds nothing on our side, on a new session and on
/// a known init alike, and consumes no prekey: when the gate admits a
/// later copy of the same init (the grow landed), it opens as a first
/// contact would have. A gate that never admits (a forged or stale
/// generation) leaves us exactly as we were; the sender's row ends at its
/// own delivery deadline.
#[tokio::test]
async fn a_deferral_holds_nothing_and_a_later_copy_opens() {
    let (alice, bob) = (Party::new(1), Party::new(2));
    let init = initiate(&alice, &bob, b"hello").await;
    let before = state(&bob).await;
    for _ in 0..3 {
        let deferred = accept(&bob, &alice, init.clone(), Some(gate(false))).await;
        assert!(
            matches!(deferred, Err(RatchetError::Deferred)),
            "{deferred:?}"
        );
        assert_eq!(state(&bob).await, before, "nothing stored or recorded");
    }
    let opened = accept(&bob, &alice, init.clone(), Some(gate(true)))
        .await
        .unwrap();
    assert_eq!(opened.inbound.plaintext, b"hello");
    assert_eq!(bob.count("ratchet_sessions").await, 1);

    // A known init's copy the gate defers leaves the stored record as is.
    let held = state(&bob).await;
    let again = accept(&bob, &alice, init, Some(gate(false))).await;
    assert!(
        matches!(again, Err(RatchetError::Deferred)) || super::super::tests::is_duplicate(&again),
        "{again:?}"
    );
    assert_eq!(state(&bob).await, held);
}
