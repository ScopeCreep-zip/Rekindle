use super::*;

#[test]
fn network_section_round_trips_as_toml() {
    let cfg = TransportConfig::default();
    let text = toml::to_string(&cfg).unwrap();
    assert!(
        !text.contains("storage_dir"),
        "the host sets the storage dir"
    );
    let parsed: TransportConfig = toml::from_str(&text).unwrap();
    assert_eq!(parsed.namespace, "rekindle");
    assert_eq!(parsed.gossip_ttl, default_gossip_ttl());
    assert!(parsed.validate().is_ok());
}

#[test]
fn network_keys_are_snake_case_and_strict() {
    let parsed: TransportConfig = toml::from_str(
        "gossip_ttl = 7\n[safety.voice]\nstability = \"low_latency\"\nsequencing = \"no_preference\"\n",
    )
    .unwrap();
    assert_eq!(parsed.gossip_ttl, 7);
    assert_eq!(
        parsed.safety.voice.stability,
        StabilityPreference::LowLatency
    );
    assert_eq!(
        parsed.safety.voice.sequencing,
        SequencingPreference::NoPreference
    );
    assert!(toml::from_str::<TransportConfig>("gossipTtl = 1").is_err());
    assert!(toml::from_str::<TransportConfig>("storage_dir = \"/x\"").is_err());
    assert!(toml::from_str::<TransportConfig>("[safety.text]\nhops = 3").is_err());
}

#[test]
fn validates_namespace_and_gossip_ttl() {
    let mut cfg = TransportConfig {
        namespace: "has space".into(),
        ..TransportConfig::default()
    };
    assert!(cfg.validate().is_err());
    cfg.namespace = "ok-name_1".into();
    cfg.gossip_ttl = 0;
    assert!(cfg.validate().is_err());
}

#[test]
fn a_private_network_is_whole_or_refused() {
    let read = |text: &str| toml::from_str::<TransportConfig>(text);
    let table = |records: &str, key: &str| {
        format!("[veilid.private_network]\nbootstrap_records = [{records}]\nkey = \"{key}\"")
    };
    let record = "\"0|0|VLD0:abc|11.77.0.10|T5150,U5150\"";
    let config = read(&table(record, "k3y")).unwrap();
    assert!(config.validate().is_ok());
    assert!(!format!("{config:?}").contains("k3y"), "a log shows no key");
    let written = toml::to_string(&config).unwrap();
    assert_eq!(read(&written).unwrap().veilid, config.veilid);
    assert!(read("").unwrap().veilid.private_network.is_none());

    for half in [
        "[veilid.private_network]\nkey = \"k3y\"",
        "[veilid.private_network]\nbootstrap_records = [\"0|0|VLD0:abc|11.77.0.10|T5150\"]",
    ] {
        assert!(read(half).is_err(), "{half}");
    }
    for (records, key) in [
        ("", "k3y"),
        ("\"tcp://11.77.0.10:5150\"", "k3y"),
        ("\"0|0|VLD0:abc|bootstrap.example|T5150\"", "k3y"),
        ("\"0|0||11.77.0.10|T5150\"", "k3y"),
        ("\"0|0|VLD0:abc|11.77.0.10|T5150\", \"\"", "k3y"),
        (record, ""),
    ] {
        let text = table(records, key);
        assert!(read(&text).unwrap().validate().is_err(), "{text}");
    }
}

#[test]
fn safety_profile_defaults() {
    let text = SafetyProfile::default_text();
    assert_eq!(text.stability, StabilityPreference::Reliable);

    // Voice rides the same anonymity floor as text; only its
    // stability/sequencing differ (lowest-latency *within* the floor).
    let voice = SafetyProfile::default_voice();
    assert_eq!(voice.stability, StabilityPreference::LowLatency);
    assert_eq!(voice.sequencing, SequencingPreference::NoPreference);
}

#[test]
fn stale_route_depth_keys_are_rejected() {
    for (input, key) in [
        ("[safety.text]\nhop_count = 3", "hop_count"),
        ("[safety.dht]\nhop_count = 2", "hop_count"),
        ("[safety.dht]\nhop_count = 5", "hop_count"),
        ("[veilid]\nroute_hop_count = 4", "route_hop_count"),
    ] {
        let error = toml::from_str::<TransportConfig>(input).unwrap_err();
        assert!(error.to_string().contains(key));
    }
    assert_eq!(answer_wait(), std::time::Duration::from_secs(7));
}
