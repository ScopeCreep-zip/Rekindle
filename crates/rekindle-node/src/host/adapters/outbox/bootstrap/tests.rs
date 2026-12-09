#[test]
fn a_payload_round_trips_its_hash_and_record() {
    let payload = super::encode(&[7; 32], "VLD0:rec");
    assert_eq!(super::decode(&payload), Some(([7; 32], "VLD0:rec")));
    assert_eq!(super::decode(&payload[..32]), None);
    assert_eq!(super::decode(&payload[..10]), None);
}

#[test]
fn a_missing_inviter_route_defers_the_row_without_a_call() {
    assert!(matches!(
        super::route_or_defer(None),
        Err(super::AttemptOutcome::Deferred)
    ));
    assert_eq!(
        super::route_or_defer(Some(b"A".to_vec())).ok(),
        Some(b"A".to_vec())
    );
    assert_eq!(
        super::route_or_defer(Some(b"B".to_vec())).ok(),
        Some(b"B".to_vec())
    );
}
