//! The port ledger (plan E1, recipe step 6): every Tauri command in
//! `invoke.rs` is in exactly one table. `HOST_CALLS` reach the Host through
//! `HostApi` (`host_call::call`); `SHELL_LOCAL` is the shell's own (windows,
//! the tray, OS dialogs, the OS opener and launcher, deep-link reception,
//! autostart, the event subscription); `PENDING_PORT` (in `pending`) names
//! the step that moves each remaining command onto the Host. F1 requires
//! `PENDING_PORT` empty. The test below keeps the tables true to `invoke.rs` and the
//! command table.

/// How a Host-call command reaches the Host. E4.1 adds `MediaUp`, the
/// client→Host encoded-media lane (`HostApi::media_up`), with its first
/// command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostCall {
    /// One `IpcRequest`, by its `name()`.
    Request(&'static str),
}

/// `(Tauri command, how it reaches the Host)`.
pub const HOST_CALLS: &[(&str, HostCall)] = &[
    ("create_identity", HostCall::Request("IdentityCreate")),
    ("login", HostCall::Request("Unlock")),
    ("get_identity", HostCall::Request("IdentityShow")),
    ("pqxdh_bundle_info", HostCall::Request("PrekeyStatus")),
    ("logout", HostCall::Request("Logout")),
    ("list_identities", HostCall::Request("IdentityList")),
    ("delete_identity", HostCall::Request("IdentityDelete")),
    ("audit_verify", HostCall::Request("AuditVerify")),
    ("audit_export", HostCall::Request("AuditExport")),
    ("lifecycle_current", HostCall::Request("Status")),
    (
        "send_channel_message",
        HostCall::Request("ChannelMessageSend"),
    ),
    (
        "edit_channel_message",
        HostCall::Request("ChannelMessageEdit"),
    ),
    (
        "delete_channel_message",
        HostCall::Request("ChannelMessageDelete"),
    ),
    (
        "forward_channel_message",
        HostCall::Request("ChannelMessageForward"),
    ),
    (
        "admin_delete_channel_message",
        HostCall::Request("ChannelMessageAdminDelete"),
    ),
    (
        "bulk_delete_channel_messages",
        HostCall::Request("ChannelMessageBulkDelete"),
    ),
    ("send_channel_typing", HostCall::Request("ChannelTyping")),
    ("set_active_channel", HostCall::Request("ChannelSetActive")),
    ("add_reaction", HostCall::Request("ReactionAdd")),
    ("remove_reaction", HostCall::Request("ReactionRemove")),
    ("archive_thread", HostCall::Request("ThreadArchive")),
    ("unarchive_thread", HostCall::Request("ThreadUnarchive")),
    ("create_thread", HostCall::Request("ThreadCreate")),
    ("create_forum_post", HostCall::Request("CreateForumPost")),
    ("get_active_threads", HostCall::Request("ThreadListActive")),
    ("get_channel_threads", HostCall::Request("ThreadList")),
    ("get_thread_messages", HostCall::Request("ThreadMessages")),
    ("send_thread_message", HostCall::Request("ThreadSend")),
    ("close_poll", HostCall::Request("PollClose")),
    ("create_poll", HostCall::Request("PollCreate")),
    ("get_poll_results", HostCall::Request("PollResults")),
    ("vote_poll", HostCall::Request("PollVote")),
    ("get_channel_messages", HostCall::Request("ChannelMessages")),
    (
        "get_older_channel_messages",
        HostCall::Request("ChannelMessagesBefore"),
    ),
    ("intent_commit", HostCall::Request("IntentCommit")),
    ("intent_cancel", HostCall::Request("IntentCancel")),
    ("undo", HostCall::Request("Undo")),
    ("set_status", HostCall::Request("PresenceSet")),
    (
        "set_status_message",
        HostCall::Request("PresenceSetMessage"),
    ),
    ("set_nickname", HostCall::Request("ProfileSetNickname")),
    ("get_bio", HostCall::Request("ProfileBioGet")),
    ("get_friend_bio", HostCall::Request("FriendBioGet")),
    ("set_bio", HostCall::Request("ProfileSetBio")),
    (
        "set_read_receipts_enabled",
        HostCall::Request("SetReadReceiptsEnabled"),
    ),
    (
        "set_share_game_totals",
        HostCall::Request("SetShareGameTotals"),
    ),
    (
        "get_presence_policy",
        HostCall::Request("CommunityGetPresencePolicy"),
    ),
    (
        "set_presence_policy",
        HostCall::Request("CommunitySetPresencePolicy"),
    ),
    (
        "set_presence_policy_field",
        HostCall::Request("CommunitySetPresencePolicyField"),
    ),
    ("set_game_detection", HostCall::Request("SetGameDetection")),
    ("set_auto_away", HostCall::Request("SetAutoAway")),
    (
        "set_share_current_game",
        HostCall::Request("SetShareCurrentGame"),
    ),
    ("quick_wipe_arm", HostCall::Request("QuickWipeArm")),
    ("quick_wipe_disarm", HostCall::Request("QuickWipeDisarm")),
    ("get_hidden_games", HostCall::Request("HiddenGamesGet")),
    ("activity_list", HostCall::Request("ActivityList")),
    (
        "set_keep_activity_log",
        HostCall::Request("SetKeepActivityLog"),
    ),
    ("hide_game", HostCall::Request("GameHide")),
    ("unhide_game", HostCall::Request("GameUnhide")),
    ("launch_game", HostCall::Request("GameLaunch")),
    (
        "get_installed_games",
        HostCall::Request("InstalledGamesGet"),
    ),
    ("send_game_invite", HostCall::Request("GameInviteSend")),
    (
        "get_favourite_servers",
        HostCall::Request("FavouriteServersGet"),
    ),
    ("get_infoview", HostCall::Request("InfoviewGet")),
    (
        "add_favourite_server",
        HostCall::Request("FavouriteServerAdd"),
    ),
    (
        "remove_favourite_server",
        HostCall::Request("FavouriteServerRemove"),
    ),
    ("servers_view", HostCall::Request("ServersView")),
    (
        "recent_server_remove",
        HostCall::Request("RecentServerRemove"),
    ),
    ("servers_refresh", HostCall::Request("ServersRefresh")),
    ("set_avatar", HostCall::Request("ProfileSetAvatar")),
    ("get_avatar", HostCall::Request("AvatarGet")),
    ("get_skin", HostCall::Request("SkinGet")),
    (
        "get_media_device_preferences",
        HostCall::Request("MediaDevicesGet"),
    ),
    ("set_media_device", HostCall::Request("SetMediaDevice")),
    ("list_skins", HostCall::Request("SkinList")),
    ("import_skin", HostCall::Request("SkinImport")),
    ("remove_skin", HostCall::Request("SkinRemove")),
    ("select_skin", HostCall::Request("SkinSelect")),
    ("keep_skin", HostCall::Request("SkinKeep")),
    ("set_login_skin", HostCall::Request("SkinSetLogin")),
    (
        "validate_skin_draft",
        HostCall::Request("SkinValidateDraft"),
    ),
    ("skin_draft_start", HostCall::Request("SkinDraftStart")),
    ("export_skin_draft", HostCall::Request("SkinExportDraft")),
    ("import_skin_region", HostCall::Request("SkinDraftCheck")),
    ("export_skin_schema", HostCall::Request("SkinExportSchema")),
    ("run_skin_action", HostCall::Request("RunSkinAction")),
    ("set_skin_selection", HostCall::Request("SkinSelectionSet")),
    (
        "report_skin_apply_failed",
        HostCall::Request("SkinApplyFailed"),
    ),
    ("transfer_list", HostCall::Request("TransferList")),
    ("transfer_start", HostCall::Request("TransferStart")),
    ("transfer_stop", HostCall::Request("TransferStop")),
    ("transfer_open", HostCall::Request("TransferOpen")),
    ("transfer_remove", HostCall::Request("TransferRemove")),
    ("get_game_status", HostCall::Request("PresenceGet")),
    ("get_own_presence", HostCall::Request("PresenceGet")),
    ("get_game_totals", HostCall::Request("GameTotalsGet")),
    (
        "get_friend_game_totals",
        HostCall::Request("FriendGameTotalsGet"),
    ),
    ("open_external_url", HostCall::Request("LinkOpen")),
    // Friends and the 1:1 paths (plan E2.1).
    ("send_message", HostCall::Request("DmSend")),
    ("outbox_retry", HostCall::Request("OutboxRetry")),
    ("outbox_discard", HostCall::Request("OutboxDiscard")),
    // Group DMs (plan E2.6).
    ("group_dm_create", HostCall::Request("GroupDmCreate")),
    ("group_dm_accept", HostCall::Request("GroupDmAccept")),
    ("group_dm_decline", HostCall::Request("GroupDmDecline")),
    ("group_dm_leave", HostCall::Request("GroupDmLeave")),
    ("group_dm_rename", HostCall::Request("GroupDmRename")),
    ("lobby_host", HostCall::Request("LobbyHost")),
    ("lobby_join", HostCall::Request("LobbyJoin")),
    ("lobby_leave", HostCall::Request("LobbyLeave")),
    ("lobby_close", HostCall::Request("LobbyClose")),
    ("lobby_launch", HostCall::Request("LobbyLaunch")),
    ("lobby_get", HostCall::Request("LobbyGet")),
    ("group_dm_invite", HostCall::Request("GroupDmInvite")),
    ("disappearing_set", HostCall::Request("DisappearingSet")),
    ("disappearing_get", HostCall::Request("DisappearingGet")),
    (
        "update_community_info",
        HostCall::Request("CommunityUpdateInfo"),
    ),
    ("create_community", HostCall::Request("CommunityCreate")),
    ("remove_co_creator", HostCall::Request("CreatorRemove")),
    (
        "publish_community_successor",
        HostCall::Request("CommunityPublishSuccessor"),
    ),
    (
        "follow_community_successor",
        HostCall::Request("CommunityFollowSuccessor"),
    ),
    (
        "get_community_successors",
        HostCall::Request("CommunitySuccessors"),
    ),
    (
        "cancel_community_create",
        HostCall::Request("CommunityCreateCancel"),
    ),
    (
        "answer_creator_invite",
        HostCall::Request("CreatorInviteAnswer"),
    ),
    ("leave_community", HostCall::Request("CommunityLeave")),
    (
        "community_device_enrol",
        HostCall::Request("CommunityDeviceEnrol"),
    ),
    ("join_community", HostCall::Request("CommunityJoin")),
    ("get_co_creation", HostCall::Request("CoCreationSnapshot")),
    ("get_communities", HostCall::Request("CommunityList")),
    ("get_community_details", HostCall::Request("CommunityViews")),
    (
        "get_community_members",
        HostCall::Request("CommunityMembers"),
    ),
    ("create_community_invite", HostCall::Request("InviteCreate")),
    ("list_community_invites", HostCall::Request("InviteList")),
    ("revoke_community_invite", HostCall::Request("InviteRevoke")),
    ("group_dm_send", HostCall::Request("GroupDmSend")),
    ("group_dm_typing", HostCall::Request("GroupDmTyping")),
    ("group_dm_list", HostCall::Request("GroupDmList")),
    ("group_dm_messages", HostCall::Request("GroupDmMessages")),
    ("group_dm_mark_read", HostCall::Request("GroupDmMarkRead")),
    ("send_typing", HostCall::Request("DmTyping")),
    ("get_message_history", HostCall::Request("DmHistory")),
    ("mark_read", HostCall::Request("DmMarkRead")),
    (
        "add_friend_from_code",
        HostCall::Request("FriendAddFromCode"),
    ),
    ("get_friend_code", HostCall::Request("FriendCode")),
    (
        "rotate_friend_token",
        HostCall::Request("FriendTokenRotate"),
    ),
    ("remove_friend", HostCall::Request("FriendRemove")),
    ("accept_request", HostCall::Request("FriendAccept")),
    ("reject_request", HostCall::Request("FriendReject")),
    ("cancel_request", HostCall::Request("FriendCancelRequest")),
    ("retry_handshake", HostCall::Request("FriendRetryHandshake")),
    ("get_friends", HostCall::Request("FriendList")),
    ("add_game_server", HostCall::Request("GameServerAdd")),
    ("remove_game_server", HostCall::Request("GameServerRemove")),
    ("get_game_servers", HostCall::Request("GameServerList")),
    ("mark_channel_read", HostCall::Request("ChannelMarkRead")),
    (
        "set_members_on_screen",
        HostCall::Request("MembersOnScreen"),
    ),
    ("get_unread_counts", HostCall::Request("UnreadCounts")),
    ("get_audit_log", HostCall::Request("AuditLog")),
    (
        "get_community_default_notification_level",
        HostCall::Request("NotificationDefaultGet"),
    ),
    (
        "set_community_default_notification_level",
        HostCall::Request("NotificationDefaultSet"),
    ),
    (
        "get_onboarding_config",
        HostCall::Request("OnboardingConfigGet"),
    ),
    (
        "set_onboarding_config",
        HostCall::Request("OnboardingConfigSet"),
    ),
    ("get_welcome_screen", HostCall::Request("WelcomeScreenGet")),
    ("set_welcome_screen", HostCall::Request("WelcomeScreenSet")),
    (
        "submit_onboarding_answers",
        HostCall::Request("OnboardingSubmit"),
    ),
    (
        "mark_onboarding_complete",
        HostCall::Request("OnboardingComplete"),
    ),
    (
        "update_community_profile",
        HostCall::Request("CommunityUpdateProfile"),
    ),
    (
        "set_community_display_name",
        HostCall::Request("CommunitySetDisplayName"),
    ),
    (
        "get_community_avatar_data_url",
        HostCall::Request("CommunityAvatarGet"),
    ),
    (
        "set_community_avatar",
        HostCall::Request("CommunitySetAvatar"),
    ),
    (
        "set_community_banner",
        HostCall::Request("CommunitySetBanner"),
    ),
    (
        "get_community_policy",
        HostCall::Request("CommunityPolicyGet"),
    ),
    (
        "set_community_policy",
        HostCall::Request("CommunityPolicySet"),
    ),
    ("create_event", HostCall::Request("EventCreate")),
    ("edit_event", HostCall::Request("EventEdit")),
    ("delete_event", HostCall::Request("EventDelete")),
    ("cancel_event", HostCall::Request("EventCancel")),
    ("rsvp_event", HostCall::Request("EventRsvp")),
    ("set_event_rsvp", HostCall::Request("EventRsvp")),
    ("list_event_attendees", HostCall::Request("EventAttendees")),
    ("get_events", HostCall::Request("EventList")),
    ("get_pending_requests", HostCall::Request("FriendRequests")),
    (
        "get_permission_catalogue",
        HostCall::Request("PermissionCatalogue"),
    ),
    ("get_roles", HostCall::Request("RoleList")),
    ("create_role", HostCall::Request("RoleCreate")),
    ("edit_role", HostCall::Request("RoleUpdate")),
    ("delete_role", HostCall::Request("RoleDelete")),
    ("assign_role", HostCall::Request("RoleAssign")),
    ("unassign_role", HostCall::Request("RoleUnassign")),
    ("self_assign_role", HostCall::Request("RoleSelfAssign")),
    ("self_unassign_role", HostCall::Request("RoleSelfUnassign")),
    (
        "create_friend_group",
        HostCall::Request("FriendGroupCreate"),
    ),
    (
        "rename_friend_group",
        HostCall::Request("FriendGroupRename"),
    ),
    (
        "delete_friend_group",
        HostCall::Request("FriendGroupDelete"),
    ),
    ("move_friend_to_group", HostCall::Request("FriendGroupMove")),
    (
        "set_friend_nickname",
        HostCall::Request("FriendSetNickname"),
    ),
    ("generate_invite", HostCall::Request("FriendInviteCreate")),
    (
        "add_friend_from_invite",
        HostCall::Request("FriendAddFromInvite"),
    ),
    ("cancel_invite", HostCall::Request("FriendInviteCancel")),
    (
        "get_outgoing_invites",
        HostCall::Request("FriendInviteList"),
    ),
    ("block_user", HostCall::Request("FriendBlock")),
    ("unblock_user", HostCall::Request("FriendUnblock")),
    ("get_blocked_users", HostCall::Request("FriendBlockedList")),
    (
        "reset_signal_session",
        HostCall::Request("SessionResetStart"),
    ),
    // Safety numbers and verification (plan E2.3).
    (
        "get_safety_number",
        HostCall::Request("IdentitySafetyNumber"),
    ),
    (
        "mark_identity_verified",
        HostCall::Request("IdentityMarkVerified"),
    ),
    (
        "clear_identity_verification",
        HostCall::Request("IdentityClearVerification"),
    ),
    // Channel and category administration (plan E3.1).
    ("create_channel", HostCall::Request("ChannelCreate")),
    ("delete_channel", HostCall::Request("ChannelDelete")),
    ("rename_channel", HostCall::Request("ChannelRename")),
    ("move_channel", HostCall::Request("ChannelMove")),
    ("reorder_channels", HostCall::Request("ChannelReorder")),
    ("set_channel_topic", HostCall::Request("ChannelSetTopic")),
    (
        "set_channel_forum_tags",
        HostCall::Request("ChannelSetForumTags"),
    ),
    (
        "set_channel_overwrite",
        HostCall::Request("ChannelOverwriteSet"),
    ),
    (
        "delete_channel_overwrite",
        HostCall::Request("ChannelOverwriteDelete"),
    ),
    ("create_category", HostCall::Request("CategoryCreate")),
    ("delete_category", HostCall::Request("CategoryDelete")),
    ("rename_category", HostCall::Request("CategoryRename")),
    ("reorder_categories", HostCall::Request("CategoryReorder")),
    ("ban_member", HostCall::Request("Ban")),
    ("unban_member", HostCall::Request("Unban")),
    ("get_ban_list", HostCall::Request("BanList")),
    ("timeout_member", HostCall::Request("Timeout")),
    ("remove_timeout", HostCall::Request("TimeoutRemove")),
    ("remove_community_member", HostCall::Request("Kick")),
    ("set_slowmode", HostCall::Request("ChannelSetSlowmode")),
    ("list_automod_rules", HostCall::Request("AutomodRules")),
    ("set_automod_rule", HostCall::Request("AutomodRuleSet")),
    (
        "delete_automod_rule",
        HostCall::Request("AutomodRuleDelete"),
    ),
    ("block_community_member", HostCall::Request("MemberBlock")),
    (
        "unblock_community_member",
        HostCall::Request("MemberUnblock"),
    ),
    (
        "list_community_blocks",
        HostCall::Request("MemberBlockList"),
    ),
    ("get_channel_pins", HostCall::Request("ChannelPins")),
    ("pin_message", HostCall::Request("MessagePin")),
    ("unpin_message", HostCall::Request("MessageUnpin")),
    ("pin_attachment", HostCall::Request("AttachmentPin")),
    ("upload_attachment", HostCall::Request("AttachmentUpload")),
    (
        "download_attachment",
        HostCall::Request("AttachmentDownload"),
    ),
    (
        "reveal_downloaded_attachment",
        HostCall::Request("AttachmentInfo"),
    ),
    ("send_voice_message", HostCall::Request("VoiceMessageSend")),
    (
        "get_voice_message_audio",
        HostCall::Request("VoiceMessageAudio"),
    ),
    ("search_messages", HostCall::Request("MessageSearch")),
    ("local_search", HostCall::Request("LocalSearch")),
    ("upload_emoji", HostCall::Request("EmojiUpload")),
    ("upload_sticker", HostCall::Request("StickerUpload")),
    ("delete_emoji", HostCall::Request("ExpressionDelete")),
    ("list_expressions", HostCall::Request("Expressions")),
];

/// The shell's own commands.
pub const SHELL_LOCAL: &[&str] = &[
    "subscribe_events",
    "show_buddy_list",
    "quit_app",
    "open_chat_window",
    "open_community_window",
    "open_settings_window",
    "open_skin_editor_window",
    "open_skin_popup",
    "open_profile_window",
    "open_call_window",
    "get_game_name",
];

#[path = "shell_commands_pending.rs"]
pub mod pending;

/// The `generate_handler!` parser `build.rs` and the capability test use.
#[cfg(test)]
#[path = "../build_support/invoke_commands.rs"]
mod invoke_commands;

#[cfg(test)]
#[path = "shell_commands_tests.rs"]
mod tests;
