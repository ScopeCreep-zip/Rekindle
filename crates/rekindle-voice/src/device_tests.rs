use super::*;
use cpal::DeviceDirection as Dir;

/// Linux's PipeWire node table (2026-12-08, `pw-dump` with `pw-record` and
/// `pw-play` running): media.class, factory.name, node.name. cpal skips the
/// MIDI, video and driver nodes (no audio role) and adds its three synthetic
/// defaults, so the host lists the entries below.
fn linux_table() -> Vec<(&'static str, HostEntry)> {
    let entry = |direction, driver: Option<&str>| HostEntry {
        direction,
        driver: driver.map(str::to_owned),
    };
    vec![
        ("sink_default", entry(Dir::Duplex, None)),
        ("input_default", entry(Dir::Input, None)),
        ("output_default", entry(Dir::Output, None)),
        // Audio/Sink | api.alsa.pcm.sink
        (
            "alsa_output.pci-0000_00_1f.3.analog-stereo",
            entry(Dir::Duplex, Some("api.alsa.pcm.sink")),
        ),
        // Audio/Source | api.alsa.pcm.source
        (
            "alsa_input.pci-0000_00_1f.3.analog-stereo",
            entry(Dir::Input, Some("api.alsa.pcm.source")),
        ),
        // Stream/Input/Audio | (none)
        ("pw-record", entry(Dir::Input, None)),
        // Stream/Output/Audio | (none)
        ("pw-play", entry(Dir::Output, None)),
    ]
}

fn kept(rule: ListRule, direction: &DeviceDirection) -> Vec<&'static str> {
    linux_table()
        .into_iter()
        .filter(|(_, entry)| rule.keeps(direction, entry))
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn pipewire_lists_the_one_source_and_the_one_sink() {
    assert_eq!(
        kept(ListRule::PipeWireNodes, &DeviceDirection::Input),
        ["alsa_input.pci-0000_00_1f.3.analog-stereo"]
    );
    assert_eq!(
        kept(ListRule::PipeWireNodes, &DeviceDirection::Output),
        ["alsa_output.pci-0000_00_1f.3.analog-stereo"]
    );
}

#[test]
fn other_hosts_keep_their_own_lists() {
    assert_eq!(
        kept(ListRule::HostLists, &DeviceDirection::Input).len(),
        linux_table().len()
    );
}
