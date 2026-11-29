use rekindle_types::presence::{LastSeenPrecision, PresencePolicyField, ShareScope};

use super::SettingsRequest;
use crate::framing::{decode_frame, encode_frame};
use crate::protocol::{CommunityRequest, IpcRequest, Lane};

#[test]
fn location_policy_requests_round_trip_on_the_bus() {
    let read = IpcRequest::Community(CommunityRequest::Settings(
        SettingsRequest::CommunityGetPresencePolicy {
            community: "group".into(),
        },
    ));
    assert!(matches!(
        decode_frame::<IpcRequest>(&encode_frame(&read).unwrap()).unwrap(),
        IpcRequest::Community(CommunityRequest::Settings(
            SettingsRequest::CommunityGetPresencePolicy { community }
        )) if community == "group"
    ));
    assert_eq!(read.lane(), Lane::Query);

    for field in [
        PresencePolicyField::ShareOnline(true),
        PresencePolicyField::ShareLocation(ShareScope::Members),
        PresencePolicyField::ShareActivity(ShareScope::None),
        PresencePolicyField::LastSeen(LastSeenPrecision::Exact),
    ] {
        let write = IpcRequest::Community(CommunityRequest::Settings(
            SettingsRequest::CommunitySetPresencePolicyField {
                community: "group".into(),
                field,
            },
        ));
        assert!(matches!(
            decode_frame::<IpcRequest>(&encode_frame(&write).unwrap()).unwrap(),
            IpcRequest::Community(CommunityRequest::Settings(
                SettingsRequest::CommunitySetPresencePolicyField { community, field: actual }
            )) if community == "group" && actual == field
        ));
        assert_eq!(write.lane(), Lane::Write);
    }
}

fn round_trip_profile_request(request: SettingsRequest) {
    use crate::message::{Message, MessageContext, SecurityLevel};
    use crate::protocol::BusPayload;
    use std::time::Instant;
    use uuid::Uuid;

    let request = IpcRequest::Community(CommunityRequest::Settings(request));
    let expected = serde_json::to_value(&request).unwrap();
    let message = Message::new(
        &MessageContext::new(Uuid::nil()),
        BusPayload::Request(Box::new(request)),
        SecurityLevel::Open,
        Instant::now(),
    );
    let encoded = encode_frame(&message).unwrap();
    let decoded: Message<BusPayload> = decode_frame(&encoded).unwrap();
    let BusPayload::Request(request) = decoded.payload else {
        panic!("expected a request");
    };
    assert_eq!(serde_json::to_value(request).unwrap(), expected);
}

#[test]
fn set_name_round_trips_on_the_bus() {
    use rekindle_types::dto::community_profile::ProfileField;

    for display_name in [ProfileField::Set("MacUser".into()), ProfileField::Clear] {
        round_trip_profile_request(SettingsRequest::CommunitySetDisplayName {
            community: "XPlat Hall".into(),
            display_name,
        });
    }
}

#[test]
fn profile_patch_round_trips_on_the_bus() {
    use rekindle_types::dto::community_profile::{CommunityProfilePatch, ProfileField};

    round_trip_profile_request(SettingsRequest::CommunityUpdateProfile {
        community: "XPlat Hall".into(),
        patch: CommunityProfilePatch {
            bio: ProfileField::Set("Hello".into()),
            pronouns: ProfileField::Clear,
            theme_color: ProfileField::Set(0x12_34_56),
            badges: ProfileField::Set(vec!["example".into()]),
            ..CommunityProfilePatch::default()
        },
    });
}
