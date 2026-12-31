//! Every action a user can take, by name. Keys, the mouse, the palette and
//! the menus all run these, so none of them can do something the others
//! cannot, and an action without a label does not compile.

use rekindle_workspace::layout::Side;

use crate::words::refusal::{
    CANNOT_WRITE, CONNECTED, DELETE_IN_CHANNELS, DID_NOT_FAIL, HOME_TAB_STAYS, IN_NO_VOICE_ROOM,
    KEPT_ALREADY, MAY_NOT_PIN, NONE_MINIMISED, NOTHING_CLOSED, NOTHING_WRITTEN, NOT_A_THREAD,
    NOT_A_VOICE_ROOM, NOT_HIDDEN, NOT_SENT_YET, NOT_YOURS_TO_DELETE, NOWHERE_BACK, NOWHERE_FORWARD,
    NO_CONVERSATION, NO_FILE, NO_LINK, NO_MEMBER_LIST, NO_MESSAGE, NO_PANE, NO_SEARCH, NO_TEXT,
    OFFLINE, ONE_PANE, ONE_SESSION, ONLY_CHANNEL_TEXT, ONLY_ITS_AUTHOR, ON_A_PAGE,
    REACTIONS_IN_CHANNELS, ZOOMED,
};

/// Where an action is listed in help and in the key menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Panes,
    Layout,
    Tabs,
    Sessions,
    Go,
    Messages,
    Writing,
    Voice,
    More,
}

impl Group {
    pub const ALL: [Self; 9] = [
        Self::Panes,
        Self::Layout,
        Self::Tabs,
        Self::Sessions,
        Self::Go,
        Self::Messages,
        Self::Writing,
        Self::Voice,
        Self::More,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Panes => "Panes",
            Self::Layout => "Layout",
            Self::Tabs => "Tabs",
            Self::Sessions => "Sessions",
            Self::Go => "Go",
            Self::Messages => "Messages",
            Self::Writing => "Writing",
            Self::Voice => "Voice",
            Self::More => "More",
        }
    }
}

macro_rules! actions {
    ($($group:ident { $($action:ident $name:literal $label:literal $help:literal)* })*) => {
        /// One named action.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Action {
            $($(#[doc = $help] $action,)*)*
        }

        impl Action {
            pub const ALL: &'static [Self] = &[$($(Self::$action,)*)*];

            /// Its name in a keymap.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $($(Self::$action => $name,)*)* }
            }

            /// Its name in the footer, the menu and the palette.
            #[must_use]
            pub const fn label(self) -> &'static str {
                match self { $($(Self::$action => $label,)*)* }
            }

            /// What it does, in a sentence.
            #[must_use]
            pub const fn help(self) -> &'static str {
                match self { $($(Self::$action => $help,)*)* }
            }

            #[must_use]
            pub const fn group(self) -> Group {
                match self { $($(Self::$action => Group::$group,)*)* }
            }
        }
    };
}

actions! {
    Panes {
        FocusLeft "focus-left" "focus left" "Go to the pane on the left, or the sidebar."
        FocusDown "focus-down" "focus down" "Go to the pane below."
        FocusUp "focus-up" "focus up" "Go to the pane above."
        FocusRight "focus-right" "focus right" "Go to the pane on the right."
        FocusNext "focus-next" "next pane" "Go to the next pane in reading order."
        FocusLast "focus-last" "last pane" "Go to the pane used before this one."
        SplitRight "split-right" "split right" "Show this conversation in a second pane on the right."
        SplitDown "split-down" "split down" "Show this conversation in a second pane below."
        Zoom "zoom" "zoom" "Give this pane the whole stage, on this terminal only."
        Minimise "minimise" "minimise" "Put this pane in the dock. It keeps its place."
        Restore "restore" "restore" "Bring back the pane minimised last."
        RestoreAll "restore-all" "restore all" "Bring back every minimised pane."
        KeepPane "keep-pane" "keep pane" "Stop reusing this pane for the next thing browsed."
        ClosePane "close-pane" "close" "Close this pane."
        PaneLabels "pane-labels" "pane labels" "Show a letter on every pane, to go to one."
    }
    Layout {
        SwapLeft "swap-left" "swap left" "Exchange this pane with the one on the left."
        SwapDown "swap-down" "swap down" "Exchange this pane with the one below."
        SwapUp "swap-up" "swap up" "Exchange this pane with the one above."
        SwapRight "swap-right" "swap right" "Exchange this pane with the one on the right."
        ResizeLeft "resize-left" "border left" "Move this pane's border to the left."
        ResizeDown "resize-down" "border down" "Move this pane's border down."
        ResizeUp "resize-up" "border up" "Move this pane's border up."
        ResizeRight "resize-right" "border right" "Move this pane's border to the right."
        EdgeLeft "edge-left" "to left edge" "Give this pane the whole left half."
        EdgeDown "edge-down" "to bottom edge" "Give this pane the whole lower half."
        EdgeUp "edge-up" "to top edge" "Give this pane the whole upper half."
        EdgeRight "edge-right" "to right edge" "Give this pane the whole right half."
        Equalise "equalise" "equal sizes" "Give the panes of every row and column equal sizes."
        MainAndStack "main-and-stack" "main and stack" "Keep this pane large and stack the others beside it."
        Columns "columns" "columns" "Put every pane in a column of its own."
        UndoLayout "undo-layout" "undo layout" "Put the panes back where they were."
    }
    Tabs {
        NextTab "next-tab" "next tab" "Go to the next tab."
        PreviousTab "previous-tab" "previous tab" "Go to the tab before this one."
        GoToTab "go-to-tab" "go to tab" "Go to the tab of a number: the digit on the key that runs this, or the number typed before it."
        HomeTab "home-tab" "DMs" "Go to the DMs tab."
        OpenTab "open-tab" "open community" "Open a community in this session."
        CloseTab "close-tab" "close tab" "Close this destination or community tab. Communities stay joined."
        MoveTabLeft "move-tab-left" "move tab left" "Move this tab one place to the left."
        MoveTabRight "move-tab-right" "move tab right" "Move this tab one place to the right."
        Reopen "reopen" "reopen closed" "Open again what was closed last."
    }
    Sessions {
        PickSession "pick-session" "go to session" "Go to another session, or make one."
        NextSession "next-session" "next session" "Go to the next session."
        PreviousSession "previous-session" "previous session" "Go to the session before this one."
        NewSession "new-session" "new session" "Make a session and go to it."
        RenameSession "rename-session" "rename" "Give this session another name."
        DeleteSession "delete-session" "delete session" "Delete this session. It can be reopened for 14 days."
        ReopenSession "reopen-session" "reopen session" "Open again the session deleted last."
        Detach "detach" "detach" "Leave this terminal. The session stays as it is."
    }
    Go {
        GoTo "go-to" "find a conversation" "Find a person, channel, thread, group or session."
        FindMessage "find-message" "find a message" "Search the messages of every conversation on this device."
        LastPicker "last-picker""last picker" "Open the last picker as it was."
        Palette "palette" "search all actions" "Search actions by name or keyboard shortcut."
        Back "back" "back" "Go back to where the last jump left."
        Forward "forward" "forward" "Undo going back."
        NextAttention "next-attention" "next unread" "Go to the next unread mention, message or request."
        Threads "threads" "threads" "Show the threads you follow, unread first."
        Activity "activity" "activity" "Show what happened while you were away."
        Members "members" "members" "Show who is in this community."
        People "people" "people" "Friends, requests, invites and blocked people."
        UseLink "use-link" "use a link" "Paste a friend link or a community invite."
        NewGroup "new-group" "new group" "Start a group with friends."
        NewCommunity "new-community" "new community" "Make a community."
        InviteSomeone "invite-someone" "invite someone" "Make an invite to this community and copy its link."
        Servers "servers" "game servers" "Game servers, and the games that can be started."
        Profile "profile" "view profile" "The profile of who wrote the selected message, or the active one."
        ActiveProfile "active-profile" "active profile" "Its name, availability and friend link."
        Settings "settings" "settings" "How this app looks and behaves."
        Shortcuts "shortcuts" "keyboard shortcuts" "Find a shortcut by action or key, then select it to change its binding."
        NextSection "next-section" "next category" "Move to the next category in this page, keeping each category's selection."
        PreviousSection "previous-section" "previous category" "Move to the previous category in this page, keeping each category's selection."
        PanelStyle "panel-style" "panel style" "Tell panels apart by space or by frames. (tui.chrome)"
        Motion "motion" "motion" "Whether panels slide to a new place. (tui.animations)"
        AboutCommunity "about-community" "about this community" "Its roles, who sees what, and leaving it."
        AboutConversation "about-conversation" "about this conversation" "Who is in it, how long its messages stay, and leaving it."
        Connection "connection" "connection" "Whether Rekindle works, and what to do where it does not."
        Themes "themes" "themes" "Colours for the whole app. (tui.theme)"
        SwitchChrome "switch-chrome" "frames" "Draw every panel in a frame that says its name and place, or go back to none."
        ToggleSidebar "toggle-sidebar" "sidebar" "Show or hide the sidebar."
    }
    Messages {
        Next "next" "next" "Go to the next item."
        Previous "previous" "previous" "Go to the item before."
        HalfPageDown "half-page-down" "half page down" "Move down half a page."
        HalfPageUp "half-page-up" "half page up" "Move up half a page."
        PageDown "page-down" "page down" "Move down a page."
        PageUp "page-up" "page up" "Move up a page."
        First "first" "first" "Go to the first item."
        Last "last" "newest" "Go to the last item."
        FirstUnread "first-unread" "first unread" "Go to the first message not read yet."
        Open "open" "open" "Open what is selected: a thread beside its channel, a conversation, a person."
        OpenAnother "open-another" "open another" "Open what is selected in a pane of its own."
        Out "out" "back out" "Go from a thread to the message it is about, or to the sidebar."
        Search "search" "search" "Search this conversation."
        NextMatch "next-match" "next match" "Go to the next search result."
        PreviousMatch "previous-match" "previous match" "Go to the search result before."
        Reply "reply" "reply" "Answer this message."
        React "react" "react" "Add a reaction to this message, or take yours away."
        Edit "edit" "edit" "Change your message."
        Delete "delete" "delete" "Delete the selected messages."
        Copy "copy" "copy" "Copy what is selected: messages, or the part of one message."
        SelectLeft "select-left" "select left" "Move the end of the selection inside this message one character left."
        SelectRight "select-right" "select right" "Move the end of the selection inside this message one character right."
        SelectWordLeft "select-word-left" "select word left" "Move the end of the selection inside this message one word left."
        SelectWordRight "select-word-right" "select word right" "Move the end of the selection inside this message one word right."
        SelectOtherEnd "select-other-end" "other end" "Move the other end of the selection inside this message."
        PlainView "plain-view" "plain view" "Show this conversation as plain text on the terminal's own screen, to select from."
        OpenLink "open-link" "open link" "Open a link of this message in your browser, after you confirm."
        PinMessage "pin-message" "pin" "Pin this message, or unpin it."
        Reveal "reveal" "reveal" "Show a message that a rule has hidden."
        Download "download" "download" "Save this message's file."
        Retry "retry" "retry" "Send a failed message again."
        Discard "discard" "discard" "Give up on a message that was not sent."
        MarkRead "mark-read" "mark read" "Mark this whole conversation read."
        MarkUnread "mark-unread" "mark unread" "Mark this message and those after it unread."
        FollowThread "follow-thread" "follow" "Follow this thread, or stop following it."
        ItemMenu "item-menu" "more" "Show everything that can be done with what is selected."
    }
    Writing {
        Insert "insert" "write" "Write in this conversation."
        Send "send" "send" "Send what is written."
        Complete "complete" "complete" "Finish the @member, #channel or :emoji being written."
        Newline "newline""new line" "Begin a new line."
        AlsoToChannel "also-to-channel" "also to channel" "Show the reply in the channel too."
        Attach "attach" "attach a file" "Send a file."
        EditLast "edit-last" "edit last" "Change your last message."
        ClearDraft "clear-draft" "clear draft" "Throw away what is written here, after you confirm."
        RecallOlder "recall-older" "sent before" "Write again what you sent from here before. What you were writing is kept."
        RecallNewer "recall-newer" "sent after" "Go forward through what you sent, back to what you were writing."
        CharacterLeft "character-left" "left" "Move one character left."
        CharacterRight "character-right" "right" "Move one character right."
        WordLeft "word-left" "word left" "Move one word left."
        WordRight "word-right" "word right" "Move one word right."
        LineUp "line-up" "up" "Move one line up."
        LineDown "line-down" "down" "Move one line down."
        LineStart "line-start" "line start" "Move to the start of the line."
        LineEnd "line-end" "line end" "Move to the end of the line."
        DeleteCharacterBack "delete-character-back" "delete back" "Delete the character before the cursor."
        DeleteCharacter "delete-character" "delete" "Delete the character under the cursor."
        DeleteWordBack "delete-word-back" "delete word back" "Delete the word before the cursor."
        DeleteWord "delete-word" "delete word" "Delete the word after the cursor."
        DeleteToLineStart "delete-to-line-start" "delete to start" "Delete back to the start of the line."
        DeleteToLineEnd "delete-to-line-end" "delete to end" "Cut to the end of the line."
        PasteCut "paste-cut" "paste cut text" "Put back what was cut last."
        UndoText "undo-text" "undo" "Undo the last change to the text."
        RedoText "redo-text" "redo" "Do again what was undone."
    }
    Voice {
        JoinVoice "join-voice" "join voice" "Join this voice room."
        LeaveVoice "leave-voice" "leave voice" "Leave the voice room."
        Mute "mute" "mute" "Mute or unmute your microphone."
        Deafen "deafen" "deafen" "Stop or start hearing the room."
    }
    More {
        Menu "menu" "actions" "Show what can be done, by task."
        Window "window" "one window action" "Run one window action and return."
        WindowMode "window-mode" "arrange" "Stay in Window mode to arrange several panes."
        SelectMode "select-mode" "select" "Select several messages."
        Escape "escape" "back" "Go back exactly one level."
        Accept "accept" "choose" "Choose what is selected in this list."
        AcceptBeside "accept-beside" "split right" "Open what is selected on the right."
        ChangeKey "change-key" "change key" "Give the selected action another key."
        Help "help" "all keys" "Show every key that works here."
        Redraw "redraw" "draw again" "Draw the whole screen again, when something else wrote on it."
        Reconnect "reconnect" "reconnect""Reconnect this client to Rekindle."
        Lock "lock" "lock" "Lock Rekindle on every terminal."
    }
}

/// What the focused place can do now, as plain facts. Conditions, refusals
/// and the footer read this and nothing else.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// What is shown is the session as it is now.
    pub live: bool,
    /// The terminal tells `Ctrl+Shift+H` from `Ctrl+H`.
    pub enhanced_keyboard: bool,
    pub place: Place,
    /// Window mode was chosen, rather than one window action.
    pub arranging: bool,
    pub zoomed: bool,
    /// The panes on the stage, and in the dock.
    pub tiled: usize,
    pub minimised: usize,
    /// The focused pane can only say why its target is gone.
    pub gone: bool,
    /// The focused pane shows a thread.
    pub in_thread: bool,
    /// The focused pane is reused for the next thing browsed.
    pub reused: bool,
    /// The focused pane has a composer.
    pub writable: bool,
    pub composer_empty: bool,
    /// The composer answers or changes a message.
    pub replying: bool,
    pub searching: bool,
    pub selected: Option<Selected>,
    pub community: bool,
    pub destination: bool,
    pub can_reopen: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub sessions: usize,
    pub in_voice: bool,
    pub voice_room: bool,
}

/// Which kind of place has the keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Place {
    /// No pane is open.
    #[default]
    Nothing,
    Sidebar,
    /// A list of messages.
    Timeline,
    /// Any other list: members, threads, activity, a page.
    List,
}

/// The message the cursor is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Selected {
    pub own: bool,
    /// It is stored where others can find it.
    pub sent: bool,
    pub failed: bool,
    pub hidden: bool,
    pub has_file: bool,
    pub has_text: bool,
    /// Its text names somewhere to go.
    pub has_link: bool,
    /// It is a channel's. Only those can be changed, deleted or reacted to.
    pub in_channel: bool,
    /// We may remove what others wrote here.
    pub may_moderate: bool,
    pub may_pin: bool,
}

impl Action {
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|action| action.name() == name)
    }

    /// The direction it goes, for the ones that go in a direction.
    #[must_use]
    pub const fn side(self) -> Option<Side> {
        match self {
            Self::FocusLeft | Self::SwapLeft | Self::ResizeLeft | Self::EdgeLeft => {
                Some(Side::Left)
            }
            Self::FocusDown | Self::SwapDown | Self::ResizeDown | Self::EdgeDown => {
                Some(Side::Down)
            }
            Self::FocusUp | Self::SwapUp | Self::ResizeUp | Self::EdgeUp => Some(Side::Up),
            Self::FocusRight | Self::SwapRight | Self::ResizeRight | Self::EdgeRight => {
                Some(Side::Right)
            }
            _ => None,
        }
    }

    /// The actions whose last key works alone after this one ran from a
    /// chord, so that arranging panes does not mean typing it each time.
    #[must_use]
    pub const fn repeats(self) -> &'static [Self] {
        match self {
            Self::ResizeLeft | Self::ResizeDown | Self::ResizeUp | Self::ResizeRight => &[
                Self::ResizeLeft,
                Self::ResizeDown,
                Self::ResizeUp,
                Self::ResizeRight,
            ],
            Self::UndoLayout => &[Self::UndoLayout],
            Self::NextTab | Self::PreviousTab => &[Self::NextTab, Self::PreviousTab],
            _ => &[],
        }
    }

    /// Whether it moves or arranges the panes of a session, which are out of
    /// sight while a page is shown.
    fn is_of_panes(self) -> bool {
        matches!(self.group(), Group::Panes | Group::Layout)
            || matches!(
                self,
                Self::ToggleSidebar | Self::Out | Self::WindowMode | Self::SelectMode
            )
    }

    /// Why it cannot run now, as the user reads it. An action that cannot
    /// run says so; it is never silently ignored.
    #[must_use]
    pub fn refusal(self, state: &Snapshot) -> Option<&'static str> {
        if state.destination && self.is_of_panes() {
            return Some(ON_A_PAGE);
        }
        let checks: &[(bool, &'static str)] = match self {
            Self::SplitRight | Self::SplitDown | Self::Minimise | Self::KeepPane => &[
                (!state.live, OFFLINE),
                (state.tiled == 0, NO_PANE),
                (self == Self::KeepPane && !state.reused, KEPT_ALREADY),
            ],
            Self::Zoom | Self::PaneLabels => &[(state.tiled == 0, NO_PANE)],
            Self::ClosePane => &[(!state.live, OFFLINE), (state.tiled == 0, NO_PANE)],
            Self::Restore | Self::RestoreAll => &[
                (!state.live, OFFLINE),
                (state.minimised == 0, NONE_MINIMISED),
            ],
            Self::SwapLeft
            | Self::SwapDown
            | Self::SwapUp
            | Self::SwapRight
            | Self::ResizeLeft
            | Self::ResizeDown
            | Self::ResizeUp
            | Self::ResizeRight
            | Self::EdgeLeft
            | Self::EdgeDown
            | Self::EdgeUp
            | Self::EdgeRight
            | Self::Equalise
            | Self::MainAndStack
            | Self::Columns => &[
                (!state.live, OFFLINE),
                (state.zoomed, ZOOMED),
                (state.tiled < 2, ONE_PANE),
            ],
            Self::UndoLayout
            | Self::OpenTab
            | Self::FindMessage
            | Self::UseLink
            | Self::NewGroup
            | Self::NewCommunity => &[(!state.live, OFFLINE)],
            Self::InviteSomeone => &[
                (!state.live, OFFLINE),
                (!state.community, crate::words::asking::NOT_A_COMMUNITY),
            ],
            Self::CloseTab | Self::Search if state.destination => &[],
            Self::NextSection | Self::PreviousSection => &[(
                !state.destination,
                "Open a page such as Settings to move between categories",
            )],
            Self::CloseTab | Self::MoveTabLeft | Self::MoveTabRight => {
                &[(!state.live, OFFLINE), (!state.community, HOME_TAB_STAYS)]
            }
            Self::Members => &[(!state.community, NO_MEMBER_LIST)],
            Self::AboutCommunity => &[(!state.community, crate::words::asking::NOT_A_COMMUNITY)],
            Self::Reopen => &[(!state.live, OFFLINE), (!state.can_reopen, NOTHING_CLOSED)],
            Self::NextSession | Self::PreviousSession => &[(state.sessions < 2, ONE_SESSION)],
            Self::Back => &[(!state.can_go_back, NOWHERE_BACK)],
            Self::Forward => &[(!state.can_go_forward, NOWHERE_FORWARD)],
            Self::NextMatch | Self::PreviousMatch => &[(!state.searching, NO_SEARCH)],
            Self::AboutConversation
            | Self::FirstUnread
            | Self::Search
            | Self::SelectMode
            | Self::MarkRead
            | Self::PlainView
            | Self::SelectLeft
            | Self::SelectRight
            | Self::SelectWordLeft
            | Self::SelectWordRight
            | Self::SelectOtherEnd => &[(state.place != Place::Timeline, NO_CONVERSATION)],
            Self::ClearDraft => &[
                (!state.writable, CANNOT_WRITE),
                (state.composer_empty, NOTHING_WRITTEN),
            ],
            Self::FollowThread | Self::AlsoToChannel => &[(!state.in_thread, NOT_A_THREAD)],
            Self::Insert
            | Self::Attach
            | Self::Send
            | Self::Complete
            | Self::EditLast
            | Self::RecallOlder
            | Self::RecallNewer => &[(!state.writable, CANNOT_WRITE)],
            Self::JoinVoice => &[(!state.voice_room, NOT_A_VOICE_ROOM)],
            Self::LeaveVoice | Self::Mute | Self::Deafen => &[(!state.in_voice, IN_NO_VOICE_ROOM)],
            Self::Reconnect => &[(state.live, CONNECTED)],
            Self::Reply
            | Self::React
            | Self::Edit
            | Self::Delete
            | Self::Copy
            | Self::OpenLink
            | Self::PinMessage
            | Self::Reveal
            | Self::Download
            | Self::Retry
            | Self::Discard
            | Self::MarkUnread => return self.message_refusal(state),
            _ => &[],
        };
        first_that_holds(checks)
    }

    fn message_refusal(self, state: &Snapshot) -> Option<&'static str> {
        let Some(message) = state.selected else {
            return Some(NO_MESSAGE);
        };
        let not_sent = (!message.sent, NOT_SENT_YET);
        let not_failed = (!message.failed, DID_NOT_FAIL);
        first_that_holds(&match self {
            Self::Reply => [not_sent, (!state.writable, CANNOT_WRITE)],
            Self::React => [(!message.in_channel, REACTIONS_IN_CHANNELS), not_sent],
            Self::Edit => [
                (!message.own, ONLY_ITS_AUTHOR),
                (!message.in_channel || !message.has_text, ONLY_CHANNEL_TEXT),
            ],
            Self::Delete => [
                (!message.in_channel, DELETE_IN_CHANNELS),
                (!message.own && !message.may_moderate, NOT_YOURS_TO_DELETE),
            ],
            Self::Copy => [(!message.has_text, NO_TEXT), NOTHING_ELSE],
            Self::OpenLink => [(!message.has_link, NO_LINK), NOTHING_ELSE],
            Self::PinMessage => [not_sent, (!message.may_pin, MAY_NOT_PIN)],
            Self::Reveal => [(!message.hidden, NOT_HIDDEN), NOTHING_ELSE],
            Self::Download => [(!message.has_file, NO_FILE), NOTHING_ELSE],
            Self::Retry | Self::Discard => [not_failed, NOTHING_ELSE],
            _ => [NOTHING_ELSE, NOTHING_ELSE],
        })
    }
}

const NOTHING_ELSE: (bool, &str) = (false, "");

fn first_that_holds(checks: &[(bool, &'static str)]) -> Option<&'static str> {
    checks
        .iter()
        .find_map(|(holds, reason)| holds.then_some(*reason))
}

#[cfg(test)]
#[path = "action_tests.rs"]
mod tests;
