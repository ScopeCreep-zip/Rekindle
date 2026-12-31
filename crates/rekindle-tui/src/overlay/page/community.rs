//! A community, and one of its members.

use rekindle_client::fmt::{abbreviate_key, format_timestamp};
use rekindle_client::{ClientError, DaemonClient};
use rekindle_ipc::protocol::{
    community::lifecycle, community::members, community::settings, host, IpcRequest,
};
use rekindle_types::display::RoleDisplay;
use rekindle_types::dto::infoview::InfoviewSubject;
use rekindle_types::dto::permission_catalogue::PermissionCatalogue;
use rekindle_types::presence::{PresencePolicyField, ShareScope};

use super::{ago, infoview, Contents};
use crate::overlay::picker::{Choice, Does};
use crate::text::Safe;

pub(super) async fn member(
    client: &DaemonClient,
    community: &str,
    pseudonym: &str,
) -> Result<Contents, ClientError> {
    let members = client
        .ask(lifecycle::CommunityMembers {
            anchor: community.to_owned(),
        })
        .await?;
    let Some(member) = members
        .into_iter()
        .find(|member| member.pseudonym_key == pseudonym)
    else {
        let mut page = Contents::titled("Member");
        page.note("No longer in this community.");
        return Ok(page);
    };
    let mut page = Contents::titled(Safe::line(&member.display_name).as_str());
    page.heading("Profile");
    page.fact("Role", &member.display_role, None);
    page.fact("Status", &member.status, member.custom_status.as_deref());
    if member.last_active > 0 {
        let last = i64::try_from(member.last_active.saturating_mul(1000)).unwrap_or(i64::MAX);
        page.fact("Last active", &ago(client, last), None);
    }
    if let Some(pronouns) = &member.pronouns {
        page.fact("Pronouns", pronouns, None);
    }
    if let Some(bio) = &member.bio {
        page.note(bio);
    }
    page.entry(
        "Copy key",
        &member.fingerprint,
        Some("The key of this member, in this community only.".to_owned()),
        vec![Choice::new(
            "Copy key",
            Ok(Does::Copy(pseudonym.to_owned())),
        )],
    );
    page.heading("Moderation");
    let ask = |request: IpcRequest| Does::Ask(Box::new(request));
    let of = || (community.to_owned(), pseudonym.to_owned());
    let (community, target_pseudonym) = of();
    let kick = ask(IpcRequest::from(members::Kick {
        community,
        target_pseudonym,
        reason: None,
    }));
    let (community, target_pseudonym) = of();
    let ban = ask(IpcRequest::from(members::Ban {
        community,
        target_pseudonym,
        reason: None,
    }));
    let (community, target_pseudonym) = of();
    let block = ask(IpcRequest::from(members::MemberBlock {
        community,
        target_pseudonym,
    }));
    for (label, means, denied, does) in [
        (
            "Hide messages from this member",
            "Only on this profile. Nobody is told.",
            None,
            block,
        ),
        (
            "Kick",
            "Removes the member. An invite lets them back in.",
            member.moderation.kick,
            kick,
        ),
        (
            "Ban",
            "Removes the member and keeps them out.",
            member.moderation.ban,
            ban,
        ),
    ] {
        page.operation(label, means, denied.as_deref(), does);
    }
    Ok(page)
}

pub(super) async fn community(
    client: &DaemonClient,
    anchor: &str,
) -> Result<Contents, ClientError> {
    let detail = client
        .ask(lifecycle::CommunityInfo {
            anchor: anchor.to_owned(),
        })
        .await?;
    let policy = client
        .ask(settings::CommunityGetPresencePolicy {
            community: anchor.to_owned(),
        })
        .await?;
    let catalogue = client.ask(host::PermissionCatalogue).await?;
    let subject = InfoviewSubject::Community {
        community: anchor.to_owned(),
    };
    let view = infoview(client, subject).await?;
    let mut page = Contents::titled(Safe::line(&detail.name).as_str());

    page.heading("About");
    if !detail.description.is_empty() {
        page.note(&detail.description);
    }
    page.fact("Members", &detail.member_count.to_string(), None);
    page.fact("Channels", &detail.channels.len().to_string(), None);
    page.fact("Created", &format_timestamp(detail.created_at), None);
    page.operation(
        "Invite someone",
        "Makes a link for one person, good for 7 days, and copies it.",
        None,
        Does::Invite(anchor.to_owned()),
    );

    page.heading("Who sees which channel you are in");
    for (label, scope, means) in [
        (
            "Nobody",
            ShareScope::None,
            "Members see only that you are here.",
        ),
        (
            "Members",
            ShareScope::Members,
            "Members of this community see the channel.",
        ),
    ] {
        let in_force = policy.share_location == scope;
        let request = IpcRequest::from(settings::CommunitySetPresencePolicyField {
            community: anchor.to_owned(),
            field: PresencePolicyField::ShareLocation(scope),
        });
        page.option(label, Some(means), in_force, request);
    }

    page.heading("Roles");
    for role in &detail.roles {
        let grants = grants(role, &catalogue);
        page.fact(&role.name, &role.position_label, grants.as_deref());
    }
    page.infoview(&view);

    page.heading("Membership");
    if !detail.our_roles.is_empty() {
        page.fact("Roles held", &detail.our_roles.join(", "), None);
    }
    page.entry(
        "Copy member key",
        &abbreviate_key(&detail.our_pseudonym),
        Some("What this profile is known by in this community, and nowhere else.".to_owned()),
        vec![Choice::new(
            "Copy member key",
            Ok(Does::Copy(detail.our_pseudonym.clone())),
        )],
    );
    let leave = IpcRequest::from(lifecycle::CommunityLeave {
        anchor: anchor.to_owned(),
    });
    page.operation(
        "Leave this community",
        "Its channels close. An invite is needed to come back.",
        None,
        Does::Ask(Box::new(leave)),
    );
    Ok(page)
}

/// What `role` lets its holders do, in the catalogue's words.
fn grants(role: &RoleDisplay, catalogue: &PermissionCatalogue) -> Option<String> {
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
    (!grants.is_empty()).then(|| grants.join(", "))
}
