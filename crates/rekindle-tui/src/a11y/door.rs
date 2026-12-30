//! The door an agent acts through. It names a node of the tree it was
//! shown and an action that node offers, or hands over text. Every request
//! is checked against the tree as published before anything is done, and
//! every request gets one answer: done, with the revision that holds the
//! effect; unchanged; or refused, with the reason and what would have been
//! valid.

use ratatui::layout::Rect;

use super::{NodeId, Numbered, Role};

/// The most text one request hands over, in bytes.
pub const MOST_TEXT: usize = 16 * 1024;

/// What is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// Run `action` on `node`.
    Act { node: NodeId, action: String },
    /// Type this where text is being taken. It is never read as keys.
    Text(String),
}

/// One request, made against the tree at `revision`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub revision: u64,
    pub what: What,
}

/// Why a request was not done. Nothing changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the tree is at revision {now}; ask again against it")]
    Moved { now: u64 },
    #[error("no node has that number in this tree")]
    NoSuchNode,
    #[error("that node is not on screen")]
    OffScreen,
    #[error("that node does not offer that action now; it offers: {}", offered.join(", "))]
    NotOffered { offered: Vec<&'static str> },
    #[error("nothing is taking text; give a composer the keyboard first")]
    NothingTakesText,
    #[error("that is more text than one request hands over ({MOST_TEXT} bytes)")]
    TooLong,
    /// The action's own reason, as a person is told it.
    #[error("{0}")]
    Action(String),
}

/// The one answer to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Done: the tree at `revision` shows it.
    Done {
        revision: u64,
    },
    /// Done, and the tree is as it was.
    Unchanged,
    Refused(Refusal),
}

/// A request that passed every check, as what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admitted {
    /// Press `at`, which gives the node the cursor, then run `action`.
    Act {
        at: (u16, u16),
        action: &'static str,
    },
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    id: NodeId,
    role: Role,
    bounds: Rect,
    focused: bool,
    actions: Vec<&'static str>,
}

/// The tree a reader was last shown, as the door checks against it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Published {
    revision: u64,
    /// The tree as text, to tell one revision from the next.
    text: String,
    nodes: Vec<Entry>,
}

impl Published {
    /// Take the frame just drawn. The revision goes up when the tree is
    /// not the one before, and only then.
    pub fn publish(&mut self, text: &str, numbered: &[Numbered<'_>]) {
        if self.text != text {
            self.revision = self.revision.saturating_add(1);
            text.clone_into(&mut self.text);
        }
        self.nodes = numbered
            .iter()
            .map(|entry| Entry {
                id: entry.id,
                role: entry.node.role,
                bounds: entry.node.bounds,
                focused: entry.node.focused,
                actions: entry.node.actions.clone(),
            })
            .collect();
    }

    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// The tree as text, a node a line.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Where `node` is drawn; `None` when it is gone or not on screen.
    #[must_use]
    pub fn place(&self, node: NodeId) -> Option<(u16, u16)> {
        let entry = self.nodes.iter().find(|entry| entry.id == node)?;
        press_at(entry)
    }

    /// Check `request` against this tree. Nothing is done here.
    ///
    /// # Errors
    /// The first check that fails, with what would have passed it.
    pub fn check(&self, request: &Request) -> Result<Admitted, Refusal> {
        if request.revision != self.revision {
            return Err(Refusal::Moved { now: self.revision });
        }
        match &request.what {
            What::Text(text) => {
                if text.len() > MOST_TEXT {
                    return Err(Refusal::TooLong);
                }
                let takes_text = |entry: &Entry| {
                    entry.focused && matches!(entry.role, Role::Composer | Role::Dialog)
                };
                if !self.nodes.iter().any(takes_text) {
                    return Err(Refusal::NothingTakesText);
                }
                Ok(Admitted::Text(text.clone()))
            }
            What::Act { node, action } => {
                let entry = self.nodes.iter().find(|entry| entry.id == *node);
                let entry = entry.ok_or(Refusal::NoSuchNode)?;
                let at = press_at(entry).ok_or(Refusal::OffScreen)?;
                let offered = entry.actions.iter().find(|offered| **offered == action);
                let action = offered.copied().ok_or_else(|| Refusal::NotOffered {
                    offered: entry.actions.clone(),
                })?;
                Ok(Admitted::Act { at, action })
            }
        }
    }
}

/// The cell a press lands on to give `entry` the cursor. A pane is pressed
/// on its title, which chooses nothing inside it; anything else in its
/// middle.
fn press_at(entry: &Entry) -> Option<(u16, u16)> {
    let area = entry.bounds;
    if area.is_empty() {
        return None;
    }
    Some(match entry.role {
        Role::Pane => (area.x, area.y),
        Role::Window
        | Role::Strip
        | Role::Tab
        | Role::List
        | Role::Item
        | Role::Heading
        | Role::Message
        | Role::Composer
        | Role::Dialog
        | Role::Status
        | Role::Alert => (area.x + area.width / 2, area.y + area.height / 2),
    })
}

#[cfg(test)]
#[path = "door_tests.rs"]
mod tests;
