mod capability_reconciliation;
mod clearance_reconciliation;
mod failure_modes;
mod hello_exchange;
mod key_derivation;

use rekindle_transport_ipc::v4::crypto::keys::DerivedKeys;

/// The nine derived keys, in field order.
fn all_keys(keys: &DerivedKeys) -> [[u8; 32]; 9] {
    [
        keys.envelope_d2l, keys.envelope_l2d,
        keys.header_d2l, keys.header_l2d,
        keys.stream_d2l, keys.stream_l2d,
        keys.audit_d2l, keys.audit_l2d,
        keys.handoff,
    ]
}
