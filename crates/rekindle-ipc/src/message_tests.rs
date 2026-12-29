use super::*;

fn test_ctx() -> MessageContext {
    MessageContext::new(Uuid::nil())
}

fn at(monotonic_ms: u64, wall_ms: u64) -> Timestamp {
    in_run(5, monotonic_ms, wall_ms)
}

fn in_run(epoch: u64, monotonic_ms: u64, wall_ms: u64) -> Timestamp {
    Timestamp {
        epoch: Epoch::restored(epoch),
        monotonic_ms,
        wall_ms,
    }
}

#[test]
fn message_new_sets_wire_version() {
    let msg = Message::new(&test_ctx(), "hello", SecurityLevel::Open);
    assert_eq!(msg.wire_version, WIRE_VERSION);
}

#[test]
fn message_new_defaults_are_safe() {
    let msg = Message::new(&test_ctx(), 42u32, SecurityLevel::Open);
    // [RC-2] verified_sender_name must be None on construction.
    assert!(msg.verified_sender_name.is_none());
    // Only the server says what time it is.
    assert!(msg.timestamp.is_none());
    // correlation_id must be None on new requests.
    assert!(msg.correlation_id.is_none());
}

#[test]
fn message_roundtrip_preserves_wire_version() {
    let msg = Message::new(&test_ctx(), "test", SecurityLevel::Authenticated);
    let bytes = super::super::framing::encode_frame(&msg).unwrap();
    let decoded: Message<String> = super::super::framing::decode_frame(&bytes).unwrap();
    assert_eq!(decoded.wire_version, WIRE_VERSION);
    assert_eq!(decoded.payload, "test");
}

#[test]
fn with_correlation_sets_id() {
    let msg = Message::new(&test_ctx(), 0u8, SecurityLevel::Open);
    let corr = fresh_id();
    let msg = msg.with_correlation(corr);
    assert_eq!(msg.correlation_id, Some(corr));
}

#[test]
fn security_level_ordering() {
    assert!(SecurityLevel::Open < SecurityLevel::Authenticated);
    assert!(SecurityLevel::Authenticated < SecurityLevel::Agent);
    assert!(SecurityLevel::Agent < SecurityLevel::Internal);
    assert!(SecurityLevel::Internal < SecurityLevel::Admin);
}

#[test]
fn a_client_has_no_time_before_the_nodes_first_frame() {
    assert_eq!(NodeTime::default().now(), None);
}

#[test]
fn a_clients_time_runs_on_from_the_newest_frame() {
    let time = NodeTime::default();
    time.observe(at(1_000, 50_000));
    std::thread::sleep(std::time::Duration::from_millis(20));
    let now = time.now().unwrap();
    assert!(now.wall_ms >= 50_020, "{now:?}");
    assert_eq!(now.wall_ms - 50_000, now.monotonic_ms - 1_000);
}

/// Events and media travel on two queues, so an older frame can arrive last.
#[test]
fn an_older_frame_does_not_turn_a_clients_time_back() {
    let time = NodeTime::default();
    time.observe(at(2_000, 60_000));
    time.observe(at(1_000, 10_000));
    assert!(time.now().unwrap().wall_ms >= 60_000);
}

/// The node restarted under a client that lives on. Its count begins again
/// near nothing, and the first frame still moves the client. A frame of the
/// ended run that arrives after it does not.
#[test]
fn a_later_run_is_taken_whatever_its_count_and_an_ended_one_never() {
    let time = NodeTime::default();
    time.observe(in_run(5, 9_000_000, 60_000));
    time.observe(in_run(6, 3, 90_000));
    time.observe(in_run(5, 9_000_001, 60_001));
    let now = time.now().unwrap();
    assert_eq!(now.epoch, Epoch::restored(6));
    assert!(now.wall_ms >= 90_000, "{now:?}");
    assert!(now.monotonic_ms < 9_000_000, "{now:?}");
}

/// The node's wall clock was set back: its clients follow it.
#[test]
fn a_client_follows_the_nodes_wall_clock_when_it_is_set_back() {
    let time = NodeTime::default();
    time.observe(at(1_000, 7_200_000));
    time.observe(at(2_000, 3_600_000));
    assert!(time.now().unwrap().wall_ms < 7_200_000);
}
