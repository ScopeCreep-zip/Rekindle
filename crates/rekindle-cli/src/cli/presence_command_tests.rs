use super::{Cli, Command};
use clap::Parser;

#[test]
fn location_settings_map_to_the_host_read_and_field_write() {
    use rekindle_ipc::protocol::{
        community::settings, CommunityRequest, IpcRequest, SettingsRequest,
    };
    use rekindle_types::presence::{PresencePolicyField, ShareScope};

    for (state, scope) in [("on", ShareScope::Members), ("off", ShareScope::None)] {
        let cli = Cli::try_parse_from(["rekindle", "settings", "share-location", "Group", state])
            .unwrap();
        let Some(Command::Settings(command)) = cli.command else {
            panic!("expected settings command");
        };
        assert!(matches!(
            crate::presence::settings_request(&command),
            IpcRequest::Community(CommunityRequest::Settings(
                SettingsRequest::CommunitySetPresencePolicyField(settings::CommunitySetPresencePolicyField {
                    community,
                    field: PresencePolicyField::ShareLocation(actual),
                })
            )) if community == "Group" && actual == scope
        ));
    }

    let cli = Cli::try_parse_from([
        "rekindle",
        "settings",
        "share-location",
        "Group",
        "--format",
        "json",
    ])
    .unwrap();
    let Some(Command::Settings(command)) = cli.command else {
        panic!("expected settings command");
    };
    assert!(matches!(
        crate::presence::settings_request(&command),
        IpcRequest::Community(CommunityRequest::Settings(
            SettingsRequest::CommunityGetPresencePolicy(settings::CommunityGetPresencePolicy { community })
        )) if community == "Group"
    ));
}

#[test]
fn media_device_commands_select_and_clear_the_same_host_preferences() {
    use rekindle_ipc::protocol::{preferences, IpcRequest, PreferencesRequest};
    use rekindle_types::preferences::MediaDeviceChoice;

    let request = |args: &[&str]| {
        let cli = Cli::try_parse_from(
            ["rekindle", "settings"]
                .into_iter()
                .chain(args.iter().copied()),
        )
        .unwrap();
        let Some(Command::Settings(command)) = cli.command else {
            panic!("expected settings command");
        };
        crate::presence::settings_request(&command)
    };
    assert!(matches!(
        request(&["media-devices"]),
        IpcRequest::Preferences(PreferencesRequest::MediaDevicesGet(
            preferences::MediaDevicesGet
        ))
    ));
    assert!(matches!(
        request(&["input-device", "mic"]),
        IpcRequest::Preferences(PreferencesRequest::SetMediaDevice(preferences::SetMediaDevice { choice: MediaDeviceChoice::Input { id: Some(id) } })) if id == "mic"
    ));
    assert!(matches!(
        request(&["output-device"]),
        IpcRequest::Preferences(PreferencesRequest::SetMediaDevice(
            preferences::SetMediaDevice {
                choice: MediaDeviceChoice::Output { id: None }
            }
        ))
    ));
    assert!(matches!(
        request(&["camera", "USB camera"]),
        IpcRequest::Preferences(PreferencesRequest::SetMediaDevice(preferences::SetMediaDevice {
            choice: MediaDeviceChoice::Camera { id: None, label: Some(label) }
        })) if label == "USB camera"
    ));
}
