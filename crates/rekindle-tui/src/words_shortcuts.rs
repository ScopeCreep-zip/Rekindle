use crate::input::keymap::Table;

pub const ALL_SHORTCUTS: &str = "Keyboard shortcuts · Enter to edit";
pub const CHANGE_SHORTCUT: &str = "Change shortcut";
pub const SAVED: &str = "Shortcut saved";
pub const HELP: &str = "Type a shortcut, for example ctrl-f12 or g s. Enter saves for this client; Escape cancels. Existing shortcuts stay available.";

/// Where the shortcuts of `table` work.
#[must_use]
pub const fn scope(table: Table) -> &'static str {
    match table {
        Table::Any => "Everywhere",
        Table::Normal => "Reading",
        Table::Select => "Selecting messages",
        Table::Insert => "Writing",
        Table::Window => "Arranging panes",
        Table::Menu => "Actions menu",
        Table::Picker => "Search and choices",
        Table::Page => "Settings and profiles",
        Table::Overlay => "Dialogs",
    }
}

/// What a shortcut's row says under it: where it works and what it does.
#[must_use]
pub fn edits(table: Table, help: &str) -> String {
    format!("{} — {help} Enter edits this shortcut.", scope(table))
}

/// The chord is taken, and by what.
#[must_use]
pub fn overlaps(action: &str, table: Table) -> String {
    format!(
        "This shortcut overlaps {action} in {}. Choose another shortcut; existing bindings are unchanged.",
        scope(table)
    )
}
