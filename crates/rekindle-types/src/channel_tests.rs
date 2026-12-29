use super::*;

#[test]
fn channel_kind_roundtrip_u8() {
    for v in 0..=8u8 {
        let kind = ChannelKind::from_u8(v).unwrap();
        assert_eq!(kind.to_u8(), v);
    }
    assert!(ChannelKind::from_u8(9).is_none());
}

#[test]
fn channel_kind_roundtrip_str() {
    let kinds = [
        "text",
        "voice",
        "announcement",
        "forum",
        "stage",
        "directory",
        "media",
        "events",
        "dm",
    ];
    for s in &kinds {
        let kind: ChannelKind = s.parse().unwrap();
        assert_eq!(kind.as_str(), *s);
        assert_eq!(kind.as_ref(), *s);
        assert_eq!(kind.to_string(), *s);
    }
}

#[test]
fn channel_kind_serde_json() {
    let kind = ChannelKind::Forum;
    let json = serde_json::to_string(&kind).unwrap();
    assert_eq!(json, "\"forum\"");
    let back: ChannelKind = serde_json::from_str(&json).unwrap();
    assert_eq!(back, kind);
}
