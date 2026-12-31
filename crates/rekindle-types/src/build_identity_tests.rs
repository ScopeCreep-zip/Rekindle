use super::{describe, BuildIdentity};

fn identity() -> BuildIdentity {
    BuildIdentity {
        protocol: "0123456789abcdef".to_owned(),
        version: "0.1.0".to_owned(),
        commit: "25db5afd0f86f06b5d6be684e41d3b26f2dbcffc".to_owned(),
        committed: "2026-12-30T08:22:13+00:00".to_owned(),
        state: "dirty".to_owned(),
        release: "unreleased".to_owned(),
    }
}

#[test]
fn identity_round_trips_every_provenance_field() {
    let original = identity();
    let decoded = BuildIdentity::decode(&original.encode()).expect("valid identity");
    assert_eq!(decoded.encode(), original.encode());
    let description = describe(&original.encode());
    for field in [
        &original.protocol,
        &original.version,
        &original.commit,
        &original.committed,
        &original.state,
        &original.release,
    ] {
        assert!(
            description.contains(field),
            "missing {field}: {description}"
        );
    }
}

#[test]
fn old_peer_ids_are_evidence_not_invented_provenance() {
    let bytes = b"0123456789abcdef";
    assert!(BuildIdentity::decode(bytes).is_none());
    let description = describe(bytes);
    assert!(description.contains("protocol=0123456789abcdef"));
    assert!(description.contains("unavailable"));
}

#[test]
fn malformed_or_terminal_control_metadata_is_refused() {
    let mut bad = identity();
    bad.release = "release\u{1b}[2J".to_owned();
    assert!(BuildIdentity::decode(&bad.encode()).is_none());
    assert!(!describe(&bad.encode()).contains('\u{1b}'));
    bad.release = "x".repeat(257);
    assert!(BuildIdentity::decode(&bad.encode()).is_none());
    assert!(BuildIdentity::decode(&vec![b'x'; 2049]).is_none());
    assert!(BuildIdentity::decode(b"{}").is_none());
}
