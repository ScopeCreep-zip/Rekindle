//! One frame. It is drawn from what is held and changes nothing but where
//! things are on screen, and asks for what a pane shown lacks.

use ratatui::layout::Position;
use ratatui::Frame;
use rekindle_client::attach::{Ended, State};
use tokio::time::Instant;

use super::App;
use crate::input::action::Action;
use crate::input::key::chord_label;
use crate::input::mode::Mode;
use crate::overlay::{key_menu, Over};
use crate::pane::timeline::say;
use crate::shell::stage::Scene;
use crate::shell::strip::Strip;
use crate::shell::{self, footer, Foot, Hit};

impl App {
    pub(super) fn draw(&mut self, frame: &mut Frame<'_>) {
        if let Some(next) = self.toasts.expire(Instant::now()) {
            self.frames.at(next);
        }
        self.drop_stale_labels();
        self.screen = shell::Screen::default();
        if self.workspace().is_some() {
            self.fetch_shown();
            self.draw_session(frame);
        } else {
            self.draw_other(frame);
        }
        let whole = frame.area();
        self.toasts.draw(&self.theme, whole, frame.buffer_mut());
        self.note_read();
    }

    /// Everything that is not a session: opening, locked, over.
    fn draw_other(&mut self, frame: &mut Frame<'_>) {
        let area = frame.area();
        let retry = |app: &Self| {
            let state = app.snapshot();
            app.keymap
                .chord_for(app.table(), Action::Reconnect, &state)
                .map_or_default(|binding| chord_label(&binding.keys))
        };
        let text = match self.attached.attachment().state() {
            State::Locked => {
                let cursor = self.login.draw(&self.theme, area, frame.buffer_mut());
                if let Some(cursor) = cursor {
                    frame.set_cursor_position(cursor);
                }
                return;
            }
            State::GaveUp { stage, .. } => format!(
                "Rekindle did not answer while {}. {} tries again.",
                stage.label(),
                retry(self)
            ),
            State::Ended(Ended::Deleted) => {
                "This session was deleted, and there is no other. Start again to make one."
                    .to_owned()
            }
            State::Ended(ended) => format!("{ended}"),
            State::Opening { .. } | State::Detached | State::Live { .. } => {
                "Opening your session".to_owned()
            }
        };
        say(&text, &self.theme, area, frame.buffer_mut());
    }

    fn draw_session(&mut self, frame: &mut Frame<'_>) {
        let state = self.snapshot();
        let table = self.table();
        let repeating = self.focus.repeating();
        let hints: Vec<footer::Hint> = if repeating.is_empty() {
            footer::hints(table, &self.keymap, &state)
        } else {
            // The keys that work alone for now come before everything.
            repeating
                .iter()
                .map(|(key, action)| footer::Hint {
                    action: *action,
                    keys: key.to_string(),
                })
                .collect()
        };
        let back = self
            .focus
            .back(&state)
            .map(super::super::input::mode::Back::label);
        let mode = self.focus.mode();
        let writing = mode == Mode::Insert && self.focus.overlays().next().is_none();
        let Some((workspace, current)) = self.attached.attachment().shown() else {
            return;
        };
        let stale = (!current).then_some(match self.attached.attachment().state() {
            State::GaveUp { .. } => "NOT CONNECTED",
            _ => "RECONNECTING",
        });
        let view = self
            .views
            .entry(workspace.session().id().clone())
            .or_default();
        let scene = Scene {
            workspace,
            store: &self.store,
            composers: &self.composers,
            theme: &self.theme,
            writing,
        };
        let foot = Foot {
            mode: mode.label(),
            hints: &hints,
            back,
            stale,
        };
        self.screen = shell::draw(frame, view, self.show_sidebar, scene, &foot);
        let strip = Strip::of(view, workspace, self.screen.stage);
        let on_screen: Vec<_> = strip.visible().collect();

        let whole = frame.area();
        let mut cursor: Option<Position> = None;
        for over in self.focus.overlays_mut() {
            let area = over.area(whole);
            if let Over::Labels(labels) = over {
                labels.draw(&on_screen, &self.theme, frame.buffer_mut());
                continue;
            }
            cursor = over.draw(&self.theme, area, frame.buffer_mut());
            self.screen.add(area, Hit::Overlay);
        }
        if let Some(cursor) = cursor {
            frame.set_cursor_position(cursor);
        }
        if let Some(chord) = self.focus.chord() {
            if chord.shown_from() <= Instant::now() {
                let pages = key_menu::draw(
                    chord,
                    self.menu_page,
                    &self.keymap,
                    &state,
                    &self.theme,
                    whole,
                    frame.buffer_mut(),
                );
                self.menu_page = pages.shown;
            } else {
                self.frames.at(chord.shown_from());
            }
        }
    }

    /// Ask for what the panes on screen need. Nothing is asked for twice.
    fn fetch_shown(&mut self) {
        if self.attached.host().is_err() {
            return;
        }
        let Some((workspace, view)) = self.workspace().zip(self.view()) else {
            return;
        };
        let tiled = view.layout(workspace).tiled();
        let targets: Vec<_> = tiled
            .into_iter()
            .filter_map(|pane| Some(workspace.session().pane(pane)?.target.clone()))
            .collect();
        for target in targets {
            let needs = self.store.show(&target);
            self.need(needs);
            if let Some(of) = crate::pane::conversation(&target, &self.store) {
                let wanted = self.composers.show(&of);
                self.want(wanted);
            }
        }
    }

    /// Labels are of no use once the panes they name have changed.
    fn drop_stale_labels(&mut self) {
        let revision = self
            .workspace()
            .map_or_default(|workspace| workspace.session().revision());
        let stage = self.screen.stage;
        self.focus.close_where(
            |over| matches!(over, Over::Labels(labels) if !labels.fits(revision, stage)),
        );
    }

    /// How wide the text of the focused pane's composer is.
    pub(super) fn composer_cells(&self) -> usize {
        let width = self
            .workspace()
            .zip(self.view())
            .and_then(|(workspace, view)| {
                let focused = view.focused(workspace)?.id;
                let strip = Strip::of(view, workspace, self.screen.stage);
                let (_, area) = strip.panes.iter().find(|(pane, _)| *pane == focused)?;
                let border = u16::from(area.right() < strip.area.right());
                Some(area.width.saturating_sub(border))
            });
        crate::pane::composer::cells(width.unwrap_or(self.screen.stage.width))
    }
}
