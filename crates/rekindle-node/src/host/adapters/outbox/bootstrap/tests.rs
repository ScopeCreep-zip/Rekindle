#[test]
fn a_payload_round_trips_its_hash_and_record() {
    let payload = super::encode(&[7; 32], "VLD0:rec");
    assert_eq!(super::decode(&payload), Some(([7; 32], "VLD0:rec")));
    assert_eq!(super::decode(&payload[..32]), None);
    assert_eq!(super::decode(&payload[..10]), None);
}
