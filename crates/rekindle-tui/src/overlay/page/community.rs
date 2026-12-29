//! A community, and one of its members.

use rekindle_client::fmt::{abbreviate_key, format_timestamp};
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::{
    CommunityRequest, IpcRequest, LifecycleRequest, MemberRequest, SettingsRequest,
};
use rekindle_types::display::CommunityDetail;
use rekindle_types::dto::infoview::InfoviewSubject;
use rekindle_types::dto::permission_catalogue::PermissionCatalogue;
use rekindle_types::presence::{PresencePolicyField, PresenceSharingPolicy, ShareScope};

use super::{ago, infoview, Contents};
use crate::overlay::picker::{Choice, Does};
use crate::text::Safe;

pub(super) async fn member(
    client: &DaemonClient,
    community: &str,
    pseudonym: &str,
) -> Result<Contents, ClientError> {
    let members: Vec<rekindle_types::dto::community::CommunityMemberView> = client
        .ask_as(lifecycle(LifecycleRequest::CommunityMembers {
            anchor: community.to_owned(),
        }))
        .await?;
    let Some(member) = members
        .into_iter()
        .find(|member| member.pseudonym_key == pseudonym)
    else {
        let mut page = Contents::titled("Member");
        page.note("They are no longer in this community.");
        return Ok(page);
    };
    let mut page = Contents::titled(Safe::line(&member.display_name).as_str());
    let status = member.custom_status.clone();
    page.entry(&member.display_role, &member.status, status, Vec::new());
    for text in [&member.pronouns, &member.bio].into_iter().flatten() {
        page.note(text);
    }
    if member.last_active > 0 {
        let last = i64::try_from(member.last_active.saturating_mul(1000)).unwrap_or(i64::MAX);
        page.note(&format!("active {}", ago(client, last)));
    }
    page.entry(
        &member.fingerprint,
        "",
        Some("Their key in this community".to_owned()),
        vec![Choice::new("Copy", Ok(Does::Copy(pseudonym.to_owned())))],
    );
    page.heading("Moderation");
    let of = || (community.to_owned(), pseudonym.to_owned());
    let ask = |request: MemberRequest| {
        Does::Ask(Box::new(IpcRequest::Community(CommunityRequest::Members(
            request,
        ))))
    };
    let (community, target_pseudonym) = of();
    let kick = ask(MemberRequest::Kick {
        community,
        target_pseudonym,
        reason: None,
    });
    let (community, target_pseudonym) = of();
    let ban = ask(MemberRequest::Ban {
        community,
        target_pseudonym,
        reason: None,
    });
    let (community, target_pseudonym) = of();
    let block = ask(MemberRequest::MemberBlock {
        community,
        target_pseudonym,
    });
    for (label, denied, does) in [
        ("Hide what they write from you", None, block),
        ("Kick", member.moderation.kick, kick),
        ("Ban", member.moderation.ban, ban),
    ] {
        let choice = Choice::new(label, denied.clone().map_or(Ok(does), Err));
        page.entry(label, "", denied, vec![choice]);
    }
    Ok(page)
}

fn lifecycle(request: LifecycleRequest) -> IpcRequest {
    IpcRequest::Community(CommunityRequest::Lifecycle(request))
}

pub(super) async fn community(
    client: &DaemonClient,
    anchor: &str,
) -> Result<Contents, ClientError> {
    let detail: CommunityDetail = client
        .ask_as(lifecycle(LifecycleRequest::CommunityInfo {
            anchor: anchor.to_owned(),
        }))
        .await?;
    let policy: PresenceSharingPolicy = client
        .ask_as(IpcRequest::Community(CommunityRequest::Settings(
            SettingsRequest::CommunityGetPresencePolicy {
                community: anchor.to_owned(),
            },
        )))
        .await?;
    let catalogue: PermissionCatalogue = client.ask_as(IpcRequest::PermissionCatalogue).await?;
    let subject = InfoviewSubject::Community {
        community: anchor.to_owned(),
    };
    let view = infoview(client, subject).await?;
    let mut page = Contents::titled(Safe::line(&detail.name).as_str());
    page.entry(
        "Leave this community",
        "",
        None,
        vec![Choice::ask(
            "Leave",
            lifecycle(LifecycleRequest::CommunityLeave {
                anchor: anchor.to_owned(),
            }),
        )],
    );
    let shared = policy.share_location == ShareScope::Members;
    let other = if shared {
        ShareScope::None
    } else {
        ShareScope::Members
    };
    page.entry(
        "Show members which channel you are in",
        if shared { "on" } else { "off" },
        None,
        vec![Choice::ask(
            if shared { "Turn off" } else { "Turn on" },
            IpcRequest::Community(CommunityRequest::Settings(
                SettingsRequest::CommunitySetPresencePolicyField {
                    community: anchor.to_owned(),
                    field: PresencePolicyField::ShareLocation(other),
                },
            )),
        )],
    );
    page.entry(
        &format!("Your key here: {}", abbreviate_key(&detail.our_pseudonym)),
        "",
        None,
        vec![Choice::new(
            "Copy",
            Ok(Does::Copy(detail.our_pseudonym.clone())),
        )],
    );
    page.note(&format!("Created {}", format_timestamp(detail.created_at)));
    page.infoview(&view);
    page.heading("Roles");
    for role in &detail.roles {
        let grants: Vec<&str> = catalogue
            .groups
            .iter()
            .flat_map(|group| &group.permissions)
            .filter(|entry| {
                entry
                    .bit
                    .parse::<u64>()
                    .is_ok_and(|bit| role.permissions & bit != 0)
            })
            .map(|entry| entry.label.as_str())
            .collect();
        let grants = (!grants.is_empty()).then(|| grants.join(", "));
        page.entry(&role.name, &role.position_label, grants, Vec::new());
    }
    Ok(page)
}
