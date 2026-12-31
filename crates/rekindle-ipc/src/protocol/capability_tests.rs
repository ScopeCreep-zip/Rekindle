use super::*;
use crate::protocol::{community::messages, ChannelMessageRequest, CommunityRequest};

#[test]
fn every_capability_round_trips_by_name() {
    for capability in AgentCapability::ALL {
        assert_eq!(
            AgentCapability::parse(capability.as_str()),
            Some(*capability)
        );
    }
    assert_eq!(AgentCapability::parse("chat"), None);
}

#[test]
fn key_material_is_never_delegated() {
    assert_eq!(
        IpcRequest::Community(CommunityRequest::Messages(
            ChannelMessageRequest::MekRotate(messages::MekRotate {
                community: String::new(),
                channel: String::new()
            })
        ))
        .agent_capability(),
        None
    );
    assert_eq!(
        IpcRequest::from(crate::protocol::identity::Export {
            passphrase: rekindle_types::passphrase::Passphrase::default()
        })
        .agent_capability(),
        None
    );
    assert_eq!(
        IpcRequest::from(crate::protocol::identity::Show).agent_capability(),
        Some(AgentCapability::IdentityRead)
    );
    assert_eq!(
        IpcRequest::from(crate::protocol::dm::Inbox {
            peer_key: None,
            limit: 10
        })
        .agent_capability(),
        Some(AgentCapability::ImHistory)
    );
}

#[test]
fn a_local_file_is_never_delegated() {
    use crate::protocol::{community::pins, PinRequest};
    let pins = |request| IpcRequest::Community(CommunityRequest::Pins(request));
    let upload = PinRequest::AttachmentUpload(pins::AttachmentUpload {
        community: String::new(),
        channel_id: String::new(),
        path: "/a".into(),
    });
    let download = PinRequest::AttachmentDownload(pins::AttachmentDownload {
        community: String::new(),
        channel_id: String::new(),
        attachment_id: String::new(),
        path: "/a".into(),
    });
    assert_eq!(pins(upload).agent_capability(), None);
    assert_eq!(pins(download).agent_capability(), None);
}

#[test]
fn group_popup_infoview_keeps_direct_message_read_scope() {
    use crate::protocol::{host, InfoviewSubject};
    let request = |subject| {
        IpcRequest::from(host::InfoviewGet {
            subject,
            window: "popup-chat-info".into(),
        })
    };
    assert_eq!(
        request(InfoviewSubject::GroupDm {
            group_id: "cd".repeat(16)
        })
        .agent_capability(),
        Some(AgentCapability::ImHistory)
    );
    assert_eq!(request(InfoviewSubject::Selection).agent_capability(), None);
}
