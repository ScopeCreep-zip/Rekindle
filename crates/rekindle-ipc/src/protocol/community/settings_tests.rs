use rekindle_types::dto::community_profile::{CommunityProfilePatch, ProfileField};
use rekindle_types::presence::{LastSeenPrecision, PresencePolicyField, ShareScope};
use uuid::Uuid;

use super::{
    CommunityGetPresencePolicy, CommunitySetDisplayName, CommunitySetPresencePolicyField,
    CommunityUpdateProfile,
};
use crate::framing::{decode_frame, encode_frame};
use crate::message::{Message, MessageContext, SecurityLevel};
use crate::protocol::{BusPayload, IpcRequest, Lane};

fn round_trips(request: IpcRequest) {
    let expected = serde_json::to_value(&request).unwrap();
    let message = Message::new(
        &MessageContext::new(Uuid::nil()),
        BusPayload::Request(Box::new(request)),
        SecurityLevel::Open,
    );
    let encoded = encode_frame(&message).unwrap();
    let decoded: Message<BusPayload> = decode_frame(&encoded).unwrap();
    let BusPayload::Request(request) = decoded.payload else {
        panic!("expected a request");
    };
    assert_eq!(serde_json::to_value(request).unwrap(), expected);
}

#[test]
fn location_policy_requests_round_trip_on_the_bus() {
    let read = IpcRequest::from(CommunityGetPresencePolicy {
        community: "group".into(),
    });
    assert_eq!(read.lane(), Lane::Query);
    round_trips(read);

    for field in [
        PresencePolicyField::ShareOnline(true),
        PresencePolicyField::ShareLocation(ShareScope::Members),
        PresencePolicyField::ShareActivity(ShareScope::None),
        PresencePolicyField::LastSeen(LastSeenPrecision::Exact),
    ] {
        let write = IpcRequest::from(CommunitySetPresencePolicyField {
            community: "group".into(),
            field,
        });
        assert_eq!(write.lane(), Lane::Write);
        round_trips(write);
    }
}

#[test]
fn set_name_round_trips_on_the_bus() {
    for display_name in [ProfileField::Set("MacUser".into()), ProfileField::Clear] {
        let set = CommunitySetDisplayName {
            community: "XPlat Hall".into(),
            display_name,
        };
        round_trips(set.into());
    }
}

#[test]
fn profile_patch_round_trips_on_the_bus() {
    let update = CommunityUpdateProfile {
        community: "XPlat Hall".into(),
        patch: CommunityProfilePatch {
            bio: ProfileField::Set("Hello".into()),
            pronouns: ProfileField::Clear,
            theme_color: ProfileField::Set(0x12_34_56),
            badges: ProfileField::Set(vec!["example".into()]),
            ..CommunityProfilePatch::default()
        },
    };
    round_trips(update.into());
}
