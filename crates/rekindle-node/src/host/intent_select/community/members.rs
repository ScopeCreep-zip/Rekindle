//! The selection of a role and moderation request (plans D3.3, E3.1).

use rekindle_ipc::protocol::community::members::{
    AutomodRuleDelete, AutomodRuleSet, RoleCreate, RoleDelete, RoleSelfAssign, RoleSelfUnassign,
    RoleUpdate,
};

use super::{
    community, member_selection, members, role, DaemonContext, Fact, IntentKind, MemberRequest,
    Refusal, Reversibility, Selection, Subject,
};

/// `selection` for the role and moderation requests.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &MemberRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    match request {
        MemberRequest::RoleCreate(RoleCreate {
            community: target,
            name,
            ..
        }) => {
            let (id, _) = community(ctx, target)?;
            s.subject = Subject::Role {
                id: String::new(),
                name: name.clone(),
            };
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::DeleteRole);
            s.notifies = members(ctx, &id);
        }
        MemberRequest::RoleUpdate(RoleUpdate {
            community: target,
            role_id,
            ..
        })
        | MemberRequest::RoleDelete(RoleDelete {
            community: target,
            role_id,
        }) => {
            let (id, _) = community(ctx, target)?;
            let (name, holders) = role(ctx, &id, role_id)?;
            if matches!(request, MemberRequest::RoleDelete(_)) {
                s.facts.push(Fact::MembersAffected { count: holders });
            } else {
                s.reversibility = Reversibility::Undoable;
            }
            s.subject = Subject::Role {
                id: role_id.clone(),
                name,
            };
            s.notifies = members(ctx, &id);
        }
        MemberRequest::RoleSelfAssign(RoleSelfAssign {
            community: target,
            role_id,
        })
        | MemberRequest::RoleSelfUnassign(RoleSelfUnassign {
            community: target,
            role_id,
        }) => {
            let (id, _) = community(ctx, target)?;
            let (name, _) = role(ctx, &id, role_id)?;
            s.subject = Subject::Role {
                id: role_id.clone(),
                name,
            };
            s.reversibility = if matches!(request, MemberRequest::RoleSelfAssign(_)) {
                Reversibility::ReversibleByInverse(IntentKind::SelfUnassignRole)
            } else {
                Reversibility::ReversibleByInverse(IntentKind::SelfAssignRole)
            };
            s.notifies = members(ctx, &id);
        }
        MemberRequest::RoleAssign(_)
        | MemberRequest::RoleUnassign(_)
        | MemberRequest::Kick(_)
        | MemberRequest::Ban(_)
        | MemberRequest::Unban(_)
        | MemberRequest::Timeout(_)
        | MemberRequest::TimeoutRemove(_)
        | MemberRequest::MemberBlock(_)
        | MemberRequest::MemberUnblock(_) => member_selection(ctx, request, s)?,
        MemberRequest::AutomodRuleSet(AutomodRuleSet {
            community: target, ..
        })
        | MemberRequest::AutomodRuleDelete(AutomodRuleDelete {
            community: target, ..
        }) => {
            let (id, name) = community(ctx, target)?;

            s.subject = Subject::Community { id, name };
        }
        _ => {}
    }
    Ok(())
}
