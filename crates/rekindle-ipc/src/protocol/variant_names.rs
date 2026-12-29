//! Every `IpcRequest` leaf name has a `COMMAND_TABLE` row: the Host's gate
//! refuses a request missing one with 400. The names come from the derived
//! `Deserialize`, which hands its deserializer every variant, so a new
//! variant joins the check without anyone listing it.

use serde::de::{self, Deserialize, Deserializer, Visitor};

use super::{
    ActivityRequest, AuditRequest, ChannelMessageRequest, ChannelRequest, CommunityRequest,
    ExpressionRequest, IpcRequest, LifecycleRequest, MemberRequest, PinRequest, RichRequest,
    SettingsRequest, UnreadRequest,
};

/// The variant names a derived enum `Deserialize` declared.
#[derive(Debug)]
struct Declared(&'static [&'static str]);

impl std::fmt::Display for Declared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} variants declared", self.0.len())
    }
}

impl std::error::Error for Declared {}

impl de::Error for Declared {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Self(&[])
    }
}

/// A deserializer that answers an enum's variant list as its error.
struct VariantNames;

impl<'de> Deserializer<'de> for VariantNames {
    type Error = Declared;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Declared> {
        Err(Declared(&[]))
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Declared> {
        Err(Declared(variants))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

fn variants<'de, T: Deserialize<'de>>() -> &'static [&'static str] {
    match T::deserialize(VariantNames) {
        Err(Declared(names)) => names,
        Ok(_) => panic!("an enum never deserializes from VariantNames"),
    }
}

/// Each variant of `IpcRequest` that carries a domain's own request type,
/// with that domain's leaf names. This is the one list: a name in it is not
/// looked up itself, and its leaves are, so the two cannot come apart. A
/// domain variant missing from it is looked up by its own name, finds no
/// row, and fails the test below by name.
fn domains() -> Vec<(&'static str, Vec<&'static str>)> {
    assert_eq!(variants::<CommunityRequest>().len(), 11);
    let community = [
        variants::<LifecycleRequest>(),
        variants::<SettingsRequest>(),
        variants::<ChannelRequest>(),
        variants::<ChannelMessageRequest>(),
        variants::<UnreadRequest>(),
        variants::<AuditRequest>(),
        variants::<ActivityRequest>(),
        variants::<MemberRequest>(),
        variants::<PinRequest>(),
        variants::<RichRequest>(),
        variants::<ExpressionRequest>(),
    ]
    .concat();
    vec![
        ("Community", community),
        ("Transfer", variants::<super::TransferRequest>().to_vec()),
        ("Servers", variants::<super::ServersRequest>().to_vec()),
        ("GroupCall", variants::<super::GroupCallRequest>().to_vec()),
        ("Reading", variants::<super::ReadingRequest>().to_vec()),
        ("Following", variants::<super::FollowingRequest>().to_vec()),
        ("Draft", variants::<super::DraftRequest>().to_vec()),
        ("Workspace", variants::<super::WorkspaceRequest>().to_vec()),
        // The requests of these are types, and each states its own name.
        ("Dm", super::DmRequest::NAMES.to_vec()),
        ("Outbox", super::OutboxRequest::NAMES.to_vec()),
        ("Disappearing", super::DisappearingRequest::NAMES.to_vec()),
        ("GroupDm", super::GroupDmRequest::NAMES.to_vec()),
        ("Lobby", super::LobbyRequest::NAMES.to_vec()),
        ("Identity", super::IdentityRequest::NAMES.to_vec()),
        ("Node", super::NodeRequest::NAMES.to_vec()),
        ("QuickWipe", super::QuickWipeRequest::NAMES.to_vec()),
        ("Factor", super::FactorRequest::NAMES.to_vec()),
        ("Skin", super::SkinRequest::NAMES.to_vec()),
        ("Friend", super::FriendRequest::NAMES.to_vec()),
    ]
}

#[test]
fn every_leaf_name_has_a_command_table_row() {
    let top = variants::<IpcRequest>();
    let domains = domains();
    for (domain, leaves) in &domains {
        assert!(top.contains(domain), "{domain} is no variant of IpcRequest");
        assert!(!leaves.is_empty(), "{domain} declares no request");
    }
    let is_domain = |name: &str| domains.iter().any(|(domain, _)| *domain == name);
    let leaves = domains
        .iter()
        .flat_map(|(_, leaves)| leaves.iter().copied());
    let missing: Vec<&str> = top
        .iter()
        .copied()
        .filter(|name| !is_domain(name))
        .chain(leaves)
        .filter(|name| rekindle_types::intent::kind_of(name).is_none())
        .collect();
    assert_eq!(
        missing.len(),
        0,
        "requests with no COMMAND_TABLE row: {missing:?}"
    );
}

#[test]
fn a_domain_keeps_the_names_its_requests_had() {
    let named = |domain: &str| {
        domains()
            .into_iter()
            .find(|(name, _)| *name == domain)
            .map(|(_, leaves)| leaves)
            .unwrap_or_default()
    };
    assert_eq!(
        named("Factor"),
        ["FactorQuery", "SshKeyEnrol", "SshKeyList", "SshKeyRevoke"]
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
    assert_eq!(named("Node"), ["Status", "Shutdown", "NodeWipe"]);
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
    let request =
        IpcRequest::Community(CommunityRequest::Lifecycle(LifecycleRequest::CommunityList));
    assert_eq!(request.name(), "CommunityList");
    assert_eq!(request.lane(), super::Lane::Query);
}
