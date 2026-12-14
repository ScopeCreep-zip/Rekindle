use rekindle_codec::capnp_codec::direct::DmTypeId;

use super::Opened;

pub(super) fn heard(host: &dyn crate::operations::friend::FriendHost, peer: &str, kind: DmTypeId) {
    use crate::operations::dm::route_health;
    if kind.is_group_call_control() {
        route_health::heard_group_control(host, peer);
    } else {
        route_health::heard(host, peer);
    }
}

pub(super) fn received(kind: DmTypeId, sender: &str, init: bool) {
    if kind.is_group_call_control() {
        tracing::debug!(operation = ?kind, outcome = "received", "group call control");
    } else {
        tracing::debug!(from = %sender, ?kind, init, "1:1 frame received");
    }
}

pub(super) fn unported(opened: &Opened, carrier: &'static str) {
    let kind = opened.type_id;
    if kind.is_group_call_control() {
        tracing::debug!(operation = ?kind, outcome = "unowned", "group call control");
    } else {
        tracing::debug!(from = %opened.sender_hex, ?kind, carrier, "unported 1:1 frame dropped");
    }
}

#[cfg(test)]
#[path = "call_trace_tests.rs"]
mod tests;
