//! The names requests go by, which logs, the intent table and scripts keep.
//! That each has a row and is the only one of its name is checked over the
//! list itself, in `crate::api`.

use super::IpcRequest;

#[test]
fn a_domain_keeps_the_names_its_requests_had() {
    let named = |domain: &str| -> Vec<&str> {
        crate::api::in_domain(domain)
            .map(|action| action.request)
            .collect()
    };
    assert_eq!(
        named("Factor"),
        ["FactorQuery", "FactorEnrol", "FactorList", "FactorRevoke"]
    );
    assert_eq!(
        named("Identity"),
        [
            "IdentityCreate",
            "IdentityList",
            "Unlock",
            "Lock",
            "Logout",
            "IdentityShow",
            "IdentityExport",
            "IdentityImport",
            "IdentityRotate",
            "IdentityDelete",
        ]
    );
    assert_eq!(
        named("Node"),
        ["Status", "Shutdown", "NodeWipe", "NodeAttach", "NodeDetach"]
    );
    assert_eq!(
        named("Voice"),
        [
            "VoiceJoin",
            "VoiceLeave",
            "VoiceStatus",
            "VoiceSetMuted",
            "VoiceSetDeafened",
        ]
    );
    assert_eq!(
        named("QuickWipe"),
        ["QuickWipeArm", "QuickWipeDisarm", "QuickWipeTrigger"]
    );
    assert!(
        named("Skin").contains(&"RunSkinAction"),
        "{:?}",
        named("Skin")
    );
    assert!(named("Community").contains(&"ChannelSend"));
    assert_eq!(named("Dm"), ["DmSend", "DmTyping", "DmInbox", "DmHistory"]);
    assert_eq!(named("Outbox"), ["OutboxRetry", "OutboxDiscard"]);
    assert_eq!(
        named("Disappearing"),
        ["DisappearingSet", "DisappearingGet"]
    );
    assert_eq!(
        named("GroupDm"),
        [
            "GroupDmCreate",
            "GroupDmAccept",
            "GroupDmDecline",
            "GroupDmLeave",
            "GroupDmRename",
            "GroupDmInvite",
            "GroupDmSend",
            "GroupDmTyping",
            "GroupDmList",
            "GroupDmMessages",
        ]
    );
    assert_eq!(
        named("Lobby"),
        [
            "LobbyHost",
            "LobbyJoin",
            "LobbyLeave",
            "LobbyClose",
            "LobbyLaunch",
            "LobbyGet",
        ]
    );
}

#[test]
fn a_community_leaf_keeps_its_name() {
    let request = IpcRequest::from(super::community::lifecycle::CommunityList);
    assert_eq!(request.name(), "CommunityList");
    assert_eq!(request.lane(), super::Lane::Query);
}
