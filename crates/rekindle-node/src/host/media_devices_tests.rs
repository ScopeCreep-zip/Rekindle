//! The saved media device choices: local, each kept on its own, and none of
//! them an empty name.

use rekindle_ipc::protocol::preferences::{MediaDevicesGet, SetMediaDevice};
use rekindle_ipc::protocol::IpcResponse;
use rekindle_types::preferences::{MediaDeviceChoice, Preferences};

use super::direct_tests::ann;
use super::game_totals_tests::run;
use super::test_fixtures::ask;

#[tokio::test]
async fn media_device_choices_are_local_and_persisted_independently() {
    let dir = tempfile::tempdir().unwrap();
    let (host, _) = ann(&dir).await;

    let initial = ask(&host, MediaDevicesGet).await;
    assert_eq!(initial.input_device, None);
    assert_eq!(initial.output_device, None);
    assert_eq!(initial.video_device_label, None);

    for choice in [
        MediaDeviceChoice::Input {
            id: Some("mic".into()),
        },
        MediaDeviceChoice::Output {
            id: Some("speakers".into()),
        },
        MediaDeviceChoice::Camera {
            id: Some("webview-id".into()),
            label: Some("Camera".into()),
        },
    ] {
        ask(&host, SetMediaDevice { choice }).await;
    }
    let saved = ask(&host, MediaDevicesGet).await;
    assert_eq!(saved.input_device.as_deref(), Some("mic"));
    assert_eq!(saved.output_device.as_deref(), Some("speakers"));
    assert_eq!(saved.video_device_id.as_deref(), Some("webview-id"));
    assert_eq!(saved.video_device_label.as_deref(), Some("Camera"));

    let choice = MediaDeviceChoice::Input { id: None };
    let reset = ask(&host, SetMediaDevice { choice }).await;
    assert_eq!(
        reset,
        Preferences {
            input_device: None,
            ..saved
        }
    );

    let choice = MediaDeviceChoice::Input {
        id: Some(" ".into()),
    };
    let (answer, _) = run(&host, SetMediaDevice { choice }).await;
    assert!(
        matches!(answer, IpcResponse::Error { code: 400, .. }),
        "an empty name is refused: {answer:?}"
    );
    assert_eq!(ask(&host, MediaDevicesGet).await, reset);
}
