//! Task categories are independent of the keyboard command taxonomy.

use crate::input::action::Action;
use crate::words::overlay as words;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    People,
    Conversation,
    Voice,
    Workspace,
    Sessions,
    Help,
}

impl Task {
    pub const ALL: [Self; 6] = [
        Self::People,
        Self::Conversation,
        Self::Voice,
        Self::Workspace,
        Self::Sessions,
        Self::Help,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::People => "sheet-people",
            Self::Conversation => "sheet-conversation",
            Self::Voice => "sheet-voice",
            Self::Workspace => "sheet-workspace",
            Self::Sessions => "sheet-sessions",
            Self::Help => "sheet-help",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::People => words::TASK_PEOPLE,
            Self::Conversation => words::TASK_CONVERSATION,
            Self::Voice => words::TASK_VOICE,
            Self::Workspace => words::TASK_WORKSPACE,
            Self::Sessions => words::TASK_PROFILE,
            Self::Help => words::TASK_HELP,
        }
    }

    pub const fn actions(self) -> &'static [Action] {
        match self {
            Self::People => &[
                Action::GoTo,
                Action::People,
                Action::UseLink,
                Action::NewGroup,
                Action::OpenTab,
                Action::NewCommunity,
                Action::InviteSomeone,
                Action::Members,
                Action::AboutCommunity,
                Action::Servers,
            ],
            Self::Conversation => &[
                Action::NextAttention,
                Action::Insert,
                Action::Reply,
                Action::React,
                Action::FindMessage,
                Action::Search,
                Action::FirstUnread,
                Action::Threads,
                Action::Activity,
                Action::ItemMenu,
                Action::AboutConversation,
                Action::MarkRead,
                Action::Attach,
            ],
            Self::Voice => &[
                Action::JoinVoice,
                Action::LeaveVoice,
                Action::Mute,
                Action::Deafen,
            ],
            Self::Workspace => &[
                Action::SplitRight,
                Action::SplitDown,
                Action::Zoom,
                Action::PickSession,
                Action::NewSession,
                Action::FocusLeft,
                Action::FocusDown,
                Action::FocusUp,
                Action::FocusRight,
                Action::KeepPane,
                Action::Minimise,
                Action::Restore,
                Action::RestoreAll,
                Action::Equalise,
                Action::MainAndStack,
                Action::Columns,
                Action::UndoLayout,
                Action::ClosePane,
                Action::RenameSession,
                Action::ReopenSession,
                Action::DeleteSession,
                Action::Detach,
            ],
            Self::Sessions => &[
                Action::ActiveProfile,
                Action::Settings,
                Action::Themes,
                Action::PanelStyle,
                Action::Motion,
            ],
            Self::Help => &[
                Action::Connection,
                Action::Reconnect,
                Action::Help,
                Action::Palette,
                Action::Redraw,
            ],
        }
    }
}
