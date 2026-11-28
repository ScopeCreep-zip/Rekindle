use rekindle_types::audio::{AudioDeviceKind, VoiceFailure, VoiceStatusNotice};
use rekindle_types::dto::voice::{
    VoiceControls, VoiceDevice, VoiceDeviceSelection, VoiceDevices, VoiceEndState, VoiceJoined,
    VoiceLeft, VoiceStatus,
};
use rekindle_types::subscription_events::VoiceScope;
use serde_json::Value;

use super::to;

pub(super) fn samples(add: &mut impl FnMut(&str, Value)) {
    let community = "community".to_owned();
    let channel = "04".repeat(16);
    add(
        "voice.joined",
        to(VoiceJoined {
            joined: true,
            community: community.clone(),
            channel: channel.clone(),
            muted: false,
            deafened: false,
        }),
    );
    add(
        "voice.left",
        to(VoiceLeft {
            left: true,
            community,
            channel,
        }),
    );
    add(
        "voice.controls",
        to(VoiceControls {
            muted: true,
            deafened: false,
        }),
    );
    add(
        "voice.deviceSelection",
        to(VoiceDeviceSelection {
            input_device: Some("mic".into()),
            output_device: None,
        }),
    );
    add(
        "voice.devices",
        to(VoiceDevices {
            input_devices: vec![VoiceDevice {
                id: "mic".into(),
                name: "Microphone".into(),
                is_default: true,
                channels: 2,
            }],
            output_devices: vec![],
        }),
    );
    add(
        "voice.status",
        to(VoiceStatus {
            session: Some(VoiceScope::Dm {
                peer_key: "peer".into(),
            }),
            start_refusal: Some(VoiceStatusNotice::LeaveCall.notice()),
            muted: true,
            deafened: false,
            input: VoiceEndState::Device {
                id: "mic".into(),
                name: "Microphone".into(),
                stands_in_for: Some("usb".into()),
            },
            output: VoiceEndState::Unavailable {
                reason: VoiceFailure::NoDevice(AudioDeviceKind::Output).notice(),
            },
            notice: VoiceStatusNotice::Connected.notice(),
        }),
    );
}
