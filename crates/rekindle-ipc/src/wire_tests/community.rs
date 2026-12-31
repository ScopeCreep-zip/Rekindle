use rekindle_types::dto::community_profile::{CommunityProfilePatch, ProfileField};
use rekindle_types::dto::onboarding::{
    GuideStepDto, OnboardingConfigEdit, OnboardingOptionEdit, OnboardingQuestionEdit,
    WelcomeChannelEntryDto, WelcomeScreenDto,
};
use rekindle_types::event::{
    EventEdit, EventLocation, NewEvent, RecurrenceFrequency, RecurrenceRule,
};
use rekindle_types::governance::{AutoModAction, ExclusionGroupEdit};
use rekindle_types::image_kind::ImageKind;
use rekindle_types::presence::{
    OnboardingAnswer, PresencePolicyField, PresenceSharingPolicy, ShareScope,
};

use crate::protocol::{
    ActivityRequest, AuditRequest, CommunityRequest, ExpressionRequest, LifecycleRequest,
    MemberRequest, SettingsRequest,
};

mod messages;

use messages::{
    channel_message_request_samples, channel_request_samples, pin_request_samples,
    rich_request_samples, unread_request_samples,
};

fn new_event() -> NewEvent {
    NewEvent {
        title: "Meetup".into(),
        description: "An evening meetup".into(),
        start_time: 100,
        end_time: None,
        channel_id: None,
        max_attendees: Some(8),
        cover_image_ref: None,
        recurrence: Some(RecurrenceRule {
            frequency: RecurrenceFrequency::Weekly,
            interval: 1,
            days_of_week: None,
            until: None,
            count: Some(2),
        }),
        location: Some(EventLocation::InGame {
            game_id: 7,
            server_address: None,
        }),
    }
}

fn event_edit() -> EventEdit {
    EventEdit {
        title: Some("Renamed meetup".into()),
        ..EventEdit::default()
    }
}

fn onboarding_config() -> OnboardingConfigEdit {
    OnboardingConfigEdit {
        enabled: true,
        questions: vec![OnboardingQuestionEdit {
            question_id: None,
            title: "Choose".into(),
            description: None,
            required: true,
            single_select: true,
            options: vec![OnboardingOptionEdit {
                option_id: None,
                title: "General".into(),
                description: None,
                roles_to_assign: vec![],
                channels_to_show: vec!["general".into()],
            }],
        }],
        guide_steps: vec![GuideStepDto {
            title: "Read the rules".into(),
            description: "Start here".into(),
            channel_id: Some("rules".into()),
            emoji: None,
        }],
        ..OnboardingConfigEdit::default()
    }
}

fn welcome_screen() -> WelcomeScreenDto {
    WelcomeScreenDto {
        description: "Welcome".into(),
        channels: vec![WelcomeChannelEntryDto {
            channel_id: "general".into(),
            description: "Say hello".into(),
            emoji: None,
        }],
    }
}

pub(super) fn community_request_samples() -> Vec<CommunityRequest> {
    samples!(CommunityRequest {
        Lifecycle => lifecycle_request_samples,
        Settings => settings_request_samples,
        Channels => channel_request_samples,
        Messages => channel_message_request_samples,
        Unread => unread_request_samples,
        Audit => audit_request_samples,
        Activities => activity_request_samples,
        Members => member_request_samples,
        Pins => pin_request_samples,
        Rich => rich_request_samples,
        Expressions => expression_request_samples,
    })
}

fn activity_request_samples() -> Vec<ActivityRequest> {
    requests!(ActivityRequest in community::activities {
        EventList { community: "community".into() },
        EventAttendees {
            community: "community".into(),
            event_id: "event-id".into(),
        },
        EventCreate {
            community: "community".into(),
            event: new_event(),
        },
        EventEdit {
            community: "community".into(),
            event_id: "event-id".into(),
            edit: event_edit(),
        },
        EventCancel {
            community: "community".into(),
            event_id: "event-id".into(),
        },
        EventDelete {
            community: "community".into(),
            event_id: "event-id".into(),
        },
        EventRsvp {
            community: "community".into(),
            event_id: "event-id".into(),
            status: "status".into(),
        },
        GameServerList { community: "community".into() },
        GameServerAdd {
            community: "community".into(),
            game_id: "game-id".into(),
            label: "label".into(),
            address: "address".into(),
        },
        GameServerRemove {
            community: "community".into(),
            server_id: "server-id".into(),
        },
    })
}

fn audit_request_samples() -> Vec<AuditRequest> {
    requests!(AuditRequest in community::audit {
        AuditLog {
            community: "community".into(),
            before_timestamp: Some(7),
            limit: 3,
        },
        NotificationDefaultGet { community: "community".into() },
        NotificationDefaultSet {
            community: "community".into(),
            level: "level".into(),
        },
    })
}

fn expression_request_samples() -> Vec<ExpressionRequest> {
    requests!(ExpressionRequest in community::expressions {
        EmojiUpload {
            community: "community".into(),
            name: "name".into(),
            bytes: vec![0, 1, 255],
            kind: ImageKind::Png,
        },
        StickerUpload {
            community: "community".into(),
            name: "name".into(),
            bytes: vec![0, 1, 255],
            kind: ImageKind::Png,
            tags: vec!["one".into(), "two".into()],
        },
        ExpressionDelete {
            community: "community".into(),
            expression_id: "expression-id".into(),
        },
        Expressions { community: "community".into() },
    })
}

fn lifecycle_request_samples() -> Vec<LifecycleRequest> {
    requests!(LifecycleRequest in community::lifecycle {
        CommunityCreate {
            name: "name".into(),
            description: "description".into(),
            approval_required: true,
            co_creators: vec!["one".into(), "two".into()],
        },
        CreatorRemove {
            anchor: "anchor".into(),
            identity: "identity".into(),
        },
        CommunityCreateCancel { anchor: "anchor".into() },
        CreatorInviteAnswer {
            anchor: "anchor".into(),
            accept: true,
        },
        CommunityJoin { invite: "invite".into(), display_name: None },
        CommunityLeave { anchor: "anchor".into() },
        CommunityForget { anchor: "anchor".into() },
        CoCreationSnapshot,
        CommunityList,
        CommunityViews,
        CommunityMembers { anchor: "anchor".into() },
        CommunityInfo { anchor: "anchor".into() },
        CommunityUpdateInfo {
            anchor: "anchor".into(),
            name: Some("option".into()),
            description: Some("option".into()),
            icon_hash: Some("option".into()),
            banner_hash: Some("option".into()),
        },
        CommunityApprove {
            anchor: "anchor".into(),
            member_pseudonym: "member-pseudonym".into(),
        },
        CommunityReject {
            anchor: "anchor".into(),
            member_pseudonym: "member-pseudonym".into(),
            reason: "reason".into(),
        },
        CommunityPendingMembers { anchor: "anchor".into() },
        CommunityOfferTransfer {
            anchor: "anchor".into(),
            transfer_to: "transfer-to".into(),
        },
        CommunityWithdrawTransfer { anchor: "anchor".into() },
        CommunityAcceptTransfer { anchor: "anchor".into() },
        CommunityAnswerSuccessorLink {
            anchor: "anchor".into(),
            request: "request".into(),
        },
        CommunityPublishSuccessor {
            anchor: "anchor".into(),
            continuing: Some(vec!["option".into()]),
        },
        CommunityFollowSuccessor {
            anchor: "anchor".into(),
            new_anchor: "new-anchor".into(),
        },
        CommunitySuccessors { anchor: "anchor".into() },
        CommunityDeviceRetire {
            anchor: "anchor".into(),
            device_key: "device-key".into(),
        },
        CommunityDeviceEnrol { anchor: "anchor".into() },
        CommunityDeviceReEnrol,
        CommunityDeviceReadmit {
            anchor: "anchor".into(),
            member: "member".into(),
            device_key: "device-key".into(),
        },
        InviteCreate {
            community: "community".into(),
            max_uses: 3,
            expires_seconds: Some(7),
        },
        InviteList { community: "community".into() },
        InviteRevoke {
            community: "community".into(),
            invite_code: "invite-code".into(),
        },
    })
}

fn member_request_samples() -> Vec<MemberRequest> {
    requests!(MemberRequest in community::members {
        RoleList { community: "community".into() },
        RoleCreate {
            community: "community".into(),
            name: "name".into(),
            permissions: 7,
            color: 3,
            hoist: true,
            mentionable: true,
            self_assignable: true,
            exclusion_group: Some("option".into()),
        },
        RoleUpdate {
            community: "community".into(),
            role_id: "role-id".into(),
            name: Some("option".into()),
            permissions: Some(7),
            color: Some(3),
            position: Some(3),
            hoist: Some(false),
            mentionable: Some(false),
            self_assignable: Some(false),
            exclusion_group: ExclusionGroupEdit::Set("team".into()),
        },
        RoleDelete {
            community: "community".into(),
            role_id: "role-id".into(),
        },
        RoleAssign {
            community: "community".into(),
            member_pseudonym: "member-pseudonym".into(),
            role_id: "role-id".into(),
        },
        RoleUnassign {
            community: "community".into(),
            member_pseudonym: "member-pseudonym".into(),
            role_id: "role-id".into(),
        },
        RoleSelfAssign {
            community: "community".into(),
            role_id: "role-id".into(),
        },
        RoleSelfUnassign {
            community: "community".into(),
            role_id: "role-id".into(),
        },
        Kick {
            community: "community".into(),
            target_pseudonym: "target-pseudonym".into(),
            reason: Some("option".into()),
        },
        Ban {
            community: "community".into(),
            target_pseudonym: "target-pseudonym".into(),
            reason: Some("option".into()),
        },
        Unban {
            community: "community".into(),
            target_pseudonym: "target-pseudonym".into(),
        },
        MemberBlock {
            community: "community".into(),
            target_pseudonym: "target-pseudonym".into(),
        },
        MemberUnblock {
            community: "community".into(),
            target_pseudonym: "target-pseudonym".into(),
        },
        MemberBlockList { community: "community".into() },
        Timeout {
            community: "community".into(),
            target_pseudonym: "target-pseudonym".into(),
            duration_seconds: 7,
            reason: Some("option".into()),
        },
        TimeoutRemove {
            community: "community".into(),
            target_pseudonym: "target-pseudonym".into(),
        },
        BanList { community: "community".into() },
        AutomodRules { community: "community".into() },
        AutomodRuleSet {
            community: "community".into(),
            rule_id: Some("option".into()),
            name: "name".into(),
            enabled: true,
            keywords: vec!["one".into(), "two".into()],
            regex_patterns: vec!["one".into(), "two".into()],
            action: AutoModAction::BlurContent,
        },
        AutomodRuleDelete {
            community: "community".into(),
            rule_id: "rule-id".into(),
        },
        ModReportList { community: "community".into() },
    })
}

fn settings_request_samples() -> Vec<SettingsRequest> {
    requests!(SettingsRequest in community::settings {
        CommunityUpdateProfile {
            community: "community".into(),
            patch: CommunityProfilePatch { bio: ProfileField::Set("Bio".into()), pronouns: ProfileField::Clear, ..CommunityProfilePatch::default() },
        },
        CommunitySetDisplayName {
            community: "community".into(),
            display_name: ProfileField::Set("MacUser".into()),
        },
        CommunitySetPresencePolicy {
            community: "community".into(),
            policy: PresenceSharingPolicy::default(),
        },
        CommunitySetAvatar {
            community: "community".into(),
            image: vec![0, 1, 255],
            kind: ImageKind::Png,
        },
        CommunitySetBanner {
            community: "community".into(),
            image: vec![0, 1, 255],
            kind: ImageKind::Png,
        },
        CommunityAvatarGet {
            community: "community".into(),
            hash: "hash".into(),
        },
        CommunityPolicyGet { community: "community".into() },
        CommunityPolicySet {
            community: "community".into(),
            policy_text: Some("option".into()),
            max_joins_per_interval: 3,
            join_interval_seconds: 3,
        },
        OnboardingConfigGet { community: "community".into() },
        OnboardingConfigSet {
            community: "community".into(),
            config: onboarding_config(),
        },
        WelcomeScreenGet { community: "community".into() },
        WelcomeScreenSet {
            community: "community".into(),
            screen: welcome_screen(),
        },
        OnboardingSubmit {
            community: "community".into(),
            answers: vec![OnboardingAnswer { question_id: "question".into(), selected_options: vec!["option".into()] }],
            acknowledged_rules: true,
        },
        OnboardingComplete { community: "community".into() },
        CommunityGetPresencePolicy { community: "community".into() },
        CommunitySetPresencePolicyField {
            community: "community".into(),
            field: PresencePolicyField::ShareLocation(ShareScope::Members),
        },
    })
}
