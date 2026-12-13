//! The TUI's place in the host's event stream (plan D3.2).
//!
//! The TUI keeps the cursor of the last frame it processed, in memory and
//! in the owner-only runtime directory, so a TUI killed mid-burst and
//! started again resumes from where it stopped: the host replays what
//! followed the cursor, then `Resumed`. When the host cannot serve it
//! (`InvalidSession`: another unlock, evicted, or the TUI fell behind) the
//! TUI reloads its data and subscribes anew from the live stream.

use rekindle_types::subscription_events::{Cursor, StopReason, StreamFrame};

use super::App;
use crate::action::Action;

/// Where the cursor is kept between runs.
fn cursor_path() -> Option<std::path::PathBuf> {
    rekindle_ipc::runtime_dir()
        .ok()
        .map(|dir| dir.join("tui.cursor"))
}

/// The cursor the last run kept, if any.
pub(crate) fn load_cursor() -> Option<Cursor> {
    let bytes = std::fs::read(cursor_path()?).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_cursor(cursor: Option<Cursor>) {
    let Some(path) = cursor_path() else {
        return;
    };
    let written = match cursor {
        Some(cursor) => serde_json::to_vec(&cursor)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(&path, bytes)),
        None => match std::fs::remove_file(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        },
    };
    if let Err(e) = written {
        tracing::debug!(error = %e, "TUI cursor not kept");
    }
}

impl App {
    /// Handle one frame: an event becomes an action; the cursor follows
    /// every frame; `InvalidSession` reloads and subscribes again.
    pub(crate) async fn handle_frame(&mut self, frame: StreamFrame) {
        match frame {
            StreamFrame::Event(sequenced) => {
                // A resume restates the session's standing state first
                // (`SessionJournal::connect`): an event at or before our
                // cursor was already said, so a held withdrawn join only
                // drops its community again, without a second notice.
                let restated = self.cursor.is_some_and(|seen| {
                    seen.epoch == sequenced.cursor.epoch && sequenced.cursor.seq <= seen.seq
                });
                self.cursor = Some(sequenced.cursor);
                if restated {
                    if let rekindle_types::subscription_events::SubscriptionEvent::Membership(
                        rekindle_types::subscription_events::MembershipEvent::JoinWithdrawn {
                            ref community,
                            ..
                        },
                    ) = sequenced.event
                    {
                        self.drop_cached_community(community);
                        let _ = self.action_tx.send(Action::Render);
                        return;
                    }
                }
                if let Some(action) = self.subscription_event_to_action(sequenced.event) {
                    let _ = self.action_tx.send(action);
                }
            }
            StreamFrame::Resumed(cursor) => {
                self.cursor = Some(cursor);
                self.load_held_reviews();
            }
            StreamFrame::InvalidSession => {
                self.cursor = None;
                self.intent.replace_held(Vec::new());
                self.load_dashboard_data();
                self.load_skin();
                if let Err(e) = self.client.subscribe_all(None).await {
                    let _ = self.action_tx.send(Action::ShowToast {
                        message: format!("event stream lost: {e}"),
                        level: crate::action::ToastLevel::Error,
                    });
                } else {
                    self.load_held_reviews();
                }
            }
            // The daemon is stopping (plan E7.1). After a wipe there is
            // nothing left to show, so the TUI quits; otherwise it says so
            // and waits for the connection to close.
            StreamFrame::HostStopping { reason } => {
                let action = match reason {
                    StopReason::DataWiped => Action::Quit,
                    StopReason::Requested | StopReason::Fault => Action::ShowToast {
                        message: "the daemon is stopping".into(),
                        level: crate::action::ToastLevel::Warning,
                    },
                };
                let _ = self.action_tx.send(action);
            }
        }
    }

    /// Keep the cursor for the next run once it has moved.
    pub(crate) fn keep_cursor(&mut self) {
        if self.cursor != self.kept_cursor {
            save_cursor(self.cursor);
            self.kept_cursor = self.cursor;
        }
    }
}
