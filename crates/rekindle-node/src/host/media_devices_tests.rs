use rekindle_ipc::protocol::{IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_types::preferences::{MediaDeviceChoice, Preferences};

use crate::host::{direct_tests::ann, Host};

async fn preferences(host: &Host, request: IpcRequest) -> Preferences {
    let answer = host.call(Caller::shell(), request).await;
    let IpcResponse::Ok { data, .. } = answer else {
        panic!("expected saved preferences, got {answer:?}");
    };
    serde_json::from_value(data).unwrap()
}

#[tokio::test]
async fn media_device_choices_are_local_and_persisted_independently() {
    let dir = tempfile::tempdir().unwrap();
    let (host, _) = ann(&dir).await;

    let initial = preferences(&host, IpcRequest::MediaDevicesGet).await;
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
        preferences(&host, IpcRequest::SetMediaDevice { choice }).await;
    }
    let saved = preferences(&host, IpcRequest::MediaDevicesGet).await;
    assert_eq!(saved.input_device.as_deref(), Some("mic"));
    assert_eq!(saved.output_device.as_deref(), Some("speakers"));
    assert_eq!(saved.video_device_id.as_deref(), Some("webview-id"));
    assert_eq!(saved.video_device_label.as_deref(), Some("Camera"));

    let choice = MediaDeviceChoice::Input { id: None };
    let reset = preferences(&host, IpcRequest::SetMediaDevice { choice }).await;
    assert_eq!(
        reset,
        Preferences {
            input_device: None,
            ..saved
        }
    );
    assert_eq!(preferences(&host, IpcRequest::MediaDevicesGet).await, reset);
}
