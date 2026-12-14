use super::*;

#[test]
fn every_host_end_retires_the_matching_dedicated_window() {
    for reason in ["", "remote end", "glare", "membership changed"] {
        let event = SubscriptionEvent::Call(CallEvent::Ended {
            call_id: "ca".repeat(16),
            reason: reason.into(),
        });
        let mut retired = Vec::new();
        retire_ended_call(&event, |call| retired.push(call.to_owned()));
        assert_eq!(retired, ["ca".repeat(16)]);
    }
    let active = SubscriptionEvent::Call(CallEvent::Connected {
        call_id: "ca".repeat(16),
        direct: None,
        group_id: Some("db".repeat(16)),
    });
    retire_ended_call(&active, |_| panic!("an active call keeps its window"));
}
