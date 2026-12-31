//! A community's requests (plan E3.1): its anchor key, names, member
//! pseudonyms, roles, moderation, invites and channel keys; channels are
//! `channels`'.

use rekindle_governance::validate::bounds;
use rekindle_ipc::protocol::{
    community::activities, community::audit, community::settings, ActivityRequest, AuditRequest,
    ExpressionRequest, PinRequest, SettingsRequest, UnreadRequest,
};
use rekindle_ipc::protocol::{
    community::channels, community::lifecycle, community::members, community::messages,
    ChannelMessageRequest, ChannelRequest, LifecycleRequest, MemberRequest, RichRequest,
};
use rekindle_ipc::protocol::{CommunityRequest, Refusal};
use rekindle_types::governance::ExclusionGroupEdit;
use rekindle_types::invite::InviteLink;
use rekindle_types::key_format::{self, MAX_NOTE_LEN};
use rekindle_types::member::MAX_TIMEOUT_SECONDS;

/// The longest exclusion-group slug in bytes (the Host normalizes it to at
/// most 32 characters of ASCII).
const MAX_EXCLUSION_GROUP_LEN: usize = 32;

/// The longest community policy text, in characters (architecture §10.7).
const MAX_POLICY_TEXT_CHARS: usize = 4096;

use crate::host::adapters::governance::community_pictures::{
    is_picture_hash, MAX_UPLOAD_BYTES as MAX_PICTURE_UPLOAD_BYTES,
};

use super::community_fields::{
    audit_fields, automod_fields, block_fields, game_server_fields, role_id_field, unread_fields,
};
use super::{community, key_scope, name, opt, pseudonym, public_key, reject, text, Checked};

/// A community request's fields.
pub(super) fn check(request: &CommunityRequest) -> Checked {
    match request {
        CommunityRequest::Lifecycle(request) => check_lifecycle(request),
        CommunityRequest::Settings(request) => check_settings(request),
        CommunityRequest::Channels(request) => check_channels(request),
        CommunityRequest::Messages(request) => check_messages(request),
        CommunityRequest::Unread(request) => check_unread(request),
        CommunityRequest::Audit(request) => check_audit(request),
        CommunityRequest::Activities(request) => check_activities(request),
        CommunityRequest::Members(request) => check_members(request),
        CommunityRequest::Pins(request) => check_pins(request),
        CommunityRequest::Rich(request) => check_rich(request),
        CommunityRequest::Expressions(request) => check_expressions(request),
    }
}

/// `check` for the community lifecycle and invite requests.
pub(super) fn check_lifecycle(request: &LifecycleRequest) -> Checked {
    match request {
LifecycleRequest::CommunityList(lifecycle::CommunityList)
        | LifecycleRequest::CoCreationSnapshot(lifecycle::CoCreationSnapshot)
        | LifecycleRequest::CommunityViews(lifecycle::CommunityViews)
        | LifecycleRequest::CommunityDeviceReEnrol(lifecycle::CommunityDeviceReEnrol) => Ok(()),
LifecycleRequest::CommunityCreate(lifecycle::CommunityCreate {
            name: community_name,
            description,
            approval_required: _,
            co_creators,
        }) => {
            name(community_name, "community")?;
            co_creators.iter().try_for_each(|k| super::public_key(k, "co-creator key"))?;
            bounds::description(description)
                .map(drop)
                .map_err(|e| reject("description", &e))
        }
LifecycleRequest::CreatorRemove(lifecycle::CreatorRemove { anchor, identity }) => {
            community(anchor)?;
            super::public_key(identity, "co-creator key")
        }
LifecycleRequest::CommunityJoin(lifecycle::CommunityJoin {
            invite,
            display_name,
        }) => {
            opt(display_name.as_deref(), super::community_profile::card_name)?;
            InviteLink::parse(invite).map(drop).map_err(|e| {
                Refusal::new(
                    400,
                    format!(
                        "join requires a full invite link \
                         (rekindle://invite/{{anchor}}/{{secrets_record_key}}/{{invite_code}}/{{invite_op}}/{{invite_op_seq}}/{{frontier_seq}}): {e}"
                    ),
                )
            })
        }
LifecycleRequest::CommunityDeviceEnrol(lifecycle::CommunityDeviceEnrol { anchor }) | LifecycleRequest::CommunityLeave(lifecycle::CommunityLeave { anchor }) | LifecycleRequest::CommunityForget(lifecycle::CommunityForget { anchor }) | LifecycleRequest::CommunityInfo(lifecycle::CommunityInfo { anchor }) | LifecycleRequest::CommunityMembers(lifecycle::CommunityMembers { anchor }) | LifecycleRequest::CommunityPendingMembers(lifecycle::CommunityPendingMembers { anchor }) | LifecycleRequest::CommunityCreateCancel(lifecycle::CommunityCreateCancel { anchor }) | LifecycleRequest::CreatorInviteAnswer(lifecycle::CreatorInviteAnswer { anchor, accept: _ }) | LifecycleRequest::CommunitySuccessors(lifecycle::CommunitySuccessors { anchor }) | LifecycleRequest::CommunityWithdrawTransfer(lifecycle::CommunityWithdrawTransfer { anchor })
| LifecycleRequest::CommunityAcceptTransfer(lifecycle::CommunityAcceptTransfer { anchor }) => community(anchor),
LifecycleRequest::CommunityUpdateInfo(lifecycle::CommunityUpdateInfo {
            anchor,
            name: community_name,
            description,
            icon_hash,
            banner_hash,
        }) => {
            community(anchor)?;
            opt(community_name.as_deref(), |n| name(n, "community"))?;
            opt(description.as_deref(), |d| {
                bounds::description(d)
                    .map(drop)
                    .map_err(|e| reject("description", &e))
            })?;
            opt(icon_hash.as_deref(), |h| blob_hash(h, "icon hash"))?;
            opt(banner_hash.as_deref(), |h| blob_hash(h, "banner hash"))
        }
LifecycleRequest::CommunityApprove(lifecycle::CommunityApprove {
            anchor,
            member_pseudonym,
        }) => {
            community(anchor)?;
            pseudonym(member_pseudonym, "member pseudonym")
        }
LifecycleRequest::CommunityReject(lifecycle::CommunityReject {
            anchor,
            member_pseudonym,
            reason,
        }) => {
            community(anchor)?;
            pseudonym(member_pseudonym, "member pseudonym")?;
            text(reason, MAX_NOTE_LEN, "reason")
        }
LifecycleRequest::CommunityPublishSuccessor(lifecycle::CommunityPublishSuccessor { anchor, continuing }) => {
            community(anchor)?;
            let keys = continuing.as_deref().unwrap_or_default();
            let max = rekindle_codec::successor_invites::ENTRIES_PER_PAGE
                * rekindle_codec::successor_invites::MAX_PAGES;
            if keys.len() > max {
                return Err(Refusal::new(400, format!("over {max} continuing members")));
            }
            keys.iter().try_for_each(|k| pseudonym(k, "continuing member"))
        }
        LifecycleRequest::CommunityDeviceRetire(lifecycle::CommunityDeviceRetire { anchor, device_key }) => {
            community(anchor)?;
            public_key(device_key, "device key")
        }
LifecycleRequest::CommunityDeviceReadmit(lifecycle::CommunityDeviceReadmit {
            anchor,
            member,
            device_key,
        }) => {
            community(anchor)?;
            pseudonym(member, "member pseudonym")?;
            public_key(device_key, "device key")
        }
LifecycleRequest::CommunityFollowSuccessor(lifecycle::CommunityFollowSuccessor { anchor, new_anchor }) => {
            community(anchor)?;
            community(new_anchor)
        }
LifecycleRequest::CommunityOfferTransfer(lifecycle::CommunityOfferTransfer {
            anchor,
            transfer_to,
        }) => {
            community(anchor)?;
            pseudonym(transfer_to, "transfer recipient pseudonym")
        }
LifecycleRequest::CommunityAnswerSuccessorLink(lifecycle::CommunityAnswerSuccessorLink { anchor, request }) => {
            community(anchor)?;
            pseudonym(request, "link request op hash")
        }
LifecycleRequest::InviteList(lifecycle::InviteList { community: c })
        // Role ids, invite use counts and expiries are governance rules,
        // checked where the op is validated.
| LifecycleRequest::InviteCreate(lifecycle::InviteCreate {
            community: c,
            max_uses: _,
            expires_seconds: _,
        }) => community(c),
LifecycleRequest::InviteRevoke(lifecycle::InviteRevoke {
            community: c,
            invite_code,
        }) => {
            community(c)?;
            key_format::hex16_id(invite_code).map(drop).map_err(|e| {
                Refusal::new(
                    400,
                    format!(
                        "invalid invite id: {e} — revoke takes the 16-byte invite id from \
                         `invite list`, not the raw code, which is never published"
                    ),
                )
            })
        }
}
}

/// `check` for the profile, policy and onboarding requests.
pub(super) fn check_settings(request: &SettingsRequest) -> Checked {
    match request {
        SettingsRequest::CommunityUpdateProfile(settings::CommunityUpdateProfile {
            community: key,
            patch,
        }) => {
            community(key)?;
            super::community_profile::patch(patch)
        }
        SettingsRequest::CommunitySetDisplayName(settings::CommunitySetDisplayName {
            community: key,
            display_name,
        }) => {
            community(key)?;
            super::community_profile::display_name(display_name)
        }
        SettingsRequest::CommunityPolicyGet(settings::CommunityPolicyGet { community: key })
        | SettingsRequest::CommunityGetPresencePolicy(settings::CommunityGetPresencePolicy {
            community: key,
        })
        | SettingsRequest::CommunitySetPresencePolicyField(
            settings::CommunitySetPresencePolicyField { community: key, .. },
        )
        | SettingsRequest::CommunitySetPresencePolicy(settings::CommunitySetPresencePolicy {
            community: key,
            ..
        }) => community(key),
        SettingsRequest::CommunitySetAvatar(settings::CommunitySetAvatar {
            community: key,
            image,
            kind: _,
        })
        | SettingsRequest::CommunitySetBanner(settings::CommunitySetBanner {
            community: key,
            image,
            kind: _,
        }) => {
            community(key)?;
            if image.is_empty() || image.len() > MAX_PICTURE_UPLOAD_BYTES {
                return Err(Refusal::new(
                    400,
                    format!("a picture is 1 to {MAX_PICTURE_UPLOAD_BYTES} bytes"),
                ));
            }
            Ok(())
        }
        SettingsRequest::CommunityAvatarGet(settings::CommunityAvatarGet {
            community: key,
            hash,
        }) => {
            community(key)?;
            if is_picture_hash(hash) {
                Ok(())
            } else {
                Err(Refusal::new(
                    400,
                    "a picture hash is 64 lowercase hex digits",
                ))
            }
        }
        SettingsRequest::CommunityPolicySet(settings::CommunityPolicySet {
            community: key,
            policy_text,
            max_joins_per_interval,
            join_interval_seconds,
        }) => {
            community(key)?;
            if *max_joins_per_interval == 0 || *join_interval_seconds == 0 {
                return Err(Refusal::new(400, "the raid thresholds must be above 0"));
            }
            opt(policy_text.as_deref(), |t| {
                if t.chars().count() > MAX_POLICY_TEXT_CHARS {
                    Err(Refusal::new(
                        400,
                        format!("policy text exceeds {MAX_POLICY_TEXT_CHARS} characters"),
                    ))
                } else {
                    Ok(())
                }
            })
        }
        SettingsRequest::OnboardingConfigGet(_)
        | SettingsRequest::OnboardingConfigSet(_)
        | SettingsRequest::WelcomeScreenGet(_)
        | SettingsRequest::WelcomeScreenSet(_)
        | SettingsRequest::OnboardingSubmit(_)
        | SettingsRequest::OnboardingComplete(_) => super::community_onboarding::check(request),
    }
}

/// `check` for the channel and category requests.
pub(super) fn check_channels(request: &ChannelRequest) -> Checked {
    match request {
        ChannelRequest::ChannelList(channels::ChannelList { community: c }) => community(c),
        ChannelRequest::ChannelCreate(_)
        | ChannelRequest::ChannelDelete(_)
        | ChannelRequest::ChannelUpdate(_)
        | ChannelRequest::ChannelRename(_)
        | ChannelRequest::ChannelMove(_)
        | ChannelRequest::ChannelReorder(_)
        | ChannelRequest::ChannelSetTopic(_)
        | ChannelRequest::ChannelSetSlowmode(_)
        | ChannelRequest::ChannelSetForumTags(_)
        | ChannelRequest::ChannelOverwriteSet(_)
        | ChannelRequest::ChannelOverwriteDelete(_)
        | ChannelRequest::CategoryCreate(_)
        | ChannelRequest::CategoryDelete(_)
        | ChannelRequest::CategoryRename(_)
        | ChannelRequest::CategoryReorder(_) => super::channels::check_channels(request),
    }
}

/// `check` for the channel message and channel key requests.
pub(super) fn check_messages(request: &ChannelMessageRequest) -> Checked {
    match request {
        ChannelMessageRequest::MekList(messages::MekList { community: c }) => community(c),
        ChannelMessageRequest::ChannelSend(_)
        | ChannelMessageRequest::ChannelMessages(_)
        | ChannelMessageRequest::ChannelMessageEdit(_)
        | ChannelMessageRequest::ChannelMessageDelete(_)
        | ChannelMessageRequest::ChannelMessageForward(_)
        | ChannelMessageRequest::ChannelMessageAdminDelete(_)
        | ChannelMessageRequest::ChannelMessageBulkDelete(_)
        | ChannelMessageRequest::ChannelTyping(_)
        | ChannelMessageRequest::ChannelSetActive(_) => super::channels::check_messages(request),
        ChannelMessageRequest::MekRotate(messages::MekRotate {
            community: c,
            channel: ch,
        })
        | ChannelMessageRequest::MekRequest(messages::MekRequest {
            community: c,
            channel: ch,
            generation: _,
        }) => {
            community(c)?;
            key_scope(ch)
        }
    }
}

/// `check` for the on-screen request.
pub(super) fn check_unread(request: &UnreadRequest) -> Checked {
    unread_fields(request)
}

/// `check` for the audit and notification default requests.
pub(super) fn check_audit(request: &AuditRequest) -> Checked {
    match request {
        AuditRequest::NotificationDefaultGet(audit::NotificationDefaultGet { community: key }) => {
            community(key)
        }
        request @ (AuditRequest::AuditLog(_) | AuditRequest::NotificationDefaultSet(_)) => {
            audit_fields(request)
        }
    }
}

/// `check` for the event and game server requests.
pub(super) fn check_activities(request: &ActivityRequest) -> Checked {
    match request {
        ActivityRequest::GameServerList(activities::GameServerList { community: key }) => {
            community(key)
        }
        ActivityRequest::EventList(_)
        | ActivityRequest::EventAttendees(_)
        | ActivityRequest::EventCreate(_)
        | ActivityRequest::EventEdit(_)
        | ActivityRequest::EventCancel(_)
        | ActivityRequest::EventDelete(_)
        | ActivityRequest::EventRsvp(_) => super::community_events::check(request),
        request @ (ActivityRequest::GameServerAdd(_) | ActivityRequest::GameServerRemove(_)) => {
            game_server_fields(request)
        }
    }
}

/// `check` for the role and moderation requests.
pub(super) fn check_members(request: &MemberRequest) -> Checked {
    match request {
        MemberRequest::AutomodRules(members::AutomodRules { community: key }) => community(key),
        request @ (MemberRequest::MemberBlock(_)
        | MemberRequest::MemberUnblock(_)
        | MemberRequest::MemberBlockList(_)) => block_fields(request),
        request @ (MemberRequest::AutomodRuleSet(_) | MemberRequest::AutomodRuleDelete(_)) => {
            automod_fields(request)
        }
        MemberRequest::RoleList(members::RoleList { community: c })
        | MemberRequest::BanList(members::BanList { community: c })
        | MemberRequest::ModReportList(members::ModReportList { community: c }) => community(c),
        MemberRequest::RoleDelete(members::RoleDelete {
            community: c,
            role_id,
        })
        | MemberRequest::RoleSelfAssign(members::RoleSelfAssign {
            community: c,
            role_id,
        })
        | MemberRequest::RoleSelfUnassign(members::RoleSelfUnassign {
            community: c,
            role_id,
        }) => {
            community(c)?;
            role_id_field(role_id)
        }
        MemberRequest::RoleCreate(members::RoleCreate {
            community: c,
            name: role_name,
            exclusion_group,
            ..
        }) => {
            community(c)?;
            name(role_name, "role")?;
            opt(exclusion_group.as_deref(), |g| {
                text(g, MAX_EXCLUSION_GROUP_LEN, "exclusion group")
            })
        }
        MemberRequest::RoleUpdate(members::RoleUpdate {
            community: c,
            role_id,
            name: new_name,
            exclusion_group,
            ..
        }) => {
            community(c)?;
            role_id_field(role_id)?;
            opt(new_name.as_deref(), |n| name(n, "role"))?;
            match exclusion_group {
                ExclusionGroupEdit::Set(g) => text(g, MAX_EXCLUSION_GROUP_LEN, "exclusion group"),
                ExclusionGroupEdit::Unchanged | ExclusionGroupEdit::Clear => Ok(()),
            }
        }
        MemberRequest::RoleAssign(members::RoleAssign {
            community: c,
            member_pseudonym,
            role_id,
        })
        | MemberRequest::RoleUnassign(members::RoleUnassign {
            community: c,
            member_pseudonym,
            role_id,
        }) => {
            community(c)?;
            role_id_field(role_id)?;
            pseudonym(member_pseudonym, "member pseudonym")
        }
        MemberRequest::Unban(members::Unban {
            community: c,
            target_pseudonym,
        })
        | MemberRequest::TimeoutRemove(members::TimeoutRemove {
            community: c,
            target_pseudonym,
        }) => {
            community(c)?;
            pseudonym(target_pseudonym, "target pseudonym")
        }
        MemberRequest::Kick(members::Kick {
            community: c,
            target_pseudonym,
            reason,
        })
        | MemberRequest::Ban(members::Ban {
            community: c,
            target_pseudonym,
            reason,
        }) => {
            community(c)?;
            pseudonym(target_pseudonym, "target pseudonym")?;
            opt(reason.as_deref(), |r| text(r, MAX_NOTE_LEN, "reason"))
        }
        MemberRequest::Timeout(members::Timeout {
            community: c,
            target_pseudonym,
            duration_seconds,
            reason,
        }) => {
            community(c)?;
            pseudonym(target_pseudonym, "target pseudonym")?;
            if !bounds::timeout_ok(*duration_seconds) {
                return Err(Refusal::new(
                    400,
                    format!(
                        "timeout must be 1-{MAX_TIMEOUT_SECONDS} seconds, got {duration_seconds}"
                    ),
                ));
            }
            opt(reason.as_deref(), |r| text(r, MAX_NOTE_LEN, "reason"))
        }
    }
}

/// `check` for the pin and search requests.
pub(super) fn check_pins(request: &PinRequest) -> Checked {
    match request {
        request @ (PinRequest::ChannelPins(_)
        | PinRequest::MessagePin(_)
        | PinRequest::MessageUnpin(_)
        | PinRequest::AttachmentPin(_)
        | PinRequest::AttachmentUpload(_)
        | PinRequest::AttachmentDownload(_)
        | PinRequest::AttachmentInfo(_)
        | PinRequest::VoiceMessageSend(_)
        | PinRequest::VoiceMessageAudio(_)
        | PinRequest::MessageSearch(_)) => super::pins::check(request),
    }
}

/// `check` for the reaction, thread and poll requests.
pub(super) fn check_rich(request: &RichRequest) -> Checked {
    match request {
        RichRequest::ReactionAdd(_)
        | RichRequest::ReactionRemove(_)
        | RichRequest::ThreadCreate(_)
        | RichRequest::ThreadArchive(_)
        | RichRequest::ThreadUnarchive(_)
        | RichRequest::ThreadList(_)
        | RichRequest::ThreadListActive(_)
        | RichRequest::ThreadMessages(_)
        | RichRequest::ThreadSend(_)
        | RichRequest::CreateForumPost(_)
        | RichRequest::PollCreate(_)
        | RichRequest::PollVote(_)
        | RichRequest::PollClose(_)
        | RichRequest::PollResults(_) => super::rich_messaging::check(request),
    }
}

/// `check` for the expression requests.
pub(super) fn check_expressions(request: &ExpressionRequest) -> Checked {
    match request {
        request @ (ExpressionRequest::EmojiUpload(_)
        | ExpressionRequest::StickerUpload(_)
        | ExpressionRequest::ExpressionDelete(_)
        | ExpressionRequest::Expressions(_)) => super::expressions::check(request),
    }
}

/// A BLAKE3 content hash: 64 lowercase hex.
fn blob_hash(hash: &str, what: &str) -> Checked {
    if hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Ok(())
    } else {
        Err(Refusal::new(
            400,
            format!("invalid {what}: 64 lowercase hex"),
        ))
    }
}

#[cfg(test)]
#[path = "community_tests.rs"]
mod tests;
