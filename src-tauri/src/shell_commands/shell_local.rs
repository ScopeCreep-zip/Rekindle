//! The ledger for commands implemented by the desktop shell.

/// The shell's own commands.
pub const SHELL_LOCAL: &[&str] = &[
    "wait_skin_open",
    "start_skin_apply",
    "finish_skin_apply",
    "skin_layout",
    "subscribe_events",
    "node_time",
    "show_buddy_list",
    "quit_app",
    "open_chat_window",
    "open_community_window",
    "open_settings_window",
    "get_settings_tab",
    "select_settings_tab",
    "open_skin_editor_window",
    "open_skin_popup",
    "open_profile_window",
    "open_call_window",
    "group_ring_status",
    "get_game_name",
];
