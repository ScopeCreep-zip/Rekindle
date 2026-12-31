//! One frame. It is drawn from what is held and changes nothing but where
//! things are on screen, and asks for what a pane shown lacks.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use rekindle_client::attach::{Ended, State};
use rekindle_workspace::layout::PaneId;
use tokio::time::Instant;

use super::App;
use crate::a11y::{Node, Role};
use crate::input::action::Action;
use crate::input::key::chord_label;
use crate::input::mode::Mode;
use crate::overlay::{key_menu, Over};
use crate::pane::timeline::say;
use crate::shell::stage::{Moving, Scene};
use crate::shell::strip::Strip;
use crate::shell::{self, footer, Foot, Hit};
use crate::term::{Drawn, WINDOW_TITLE};
use crate::words::outside as words;

/// Take the keyboard from `node` and from everything under it, and every
/// action with it: what is behind a dialog is shown and offers nothing.
fn unfocus(node: &mut Node) {
    node.focused = false;
    node.actions.clear();
    node.children.iter_mut().for_each(unfocus);
}

impl App {
    /// Draw one frame into `buffer`. Returns where the terminal's cursor
    /// is left, and the links that nothing was drawn over.
    pub(super) fn draw(&mut self, whole: Rect, buffer: &mut Buffer) -> Drawn {
        self.own_keys();
        self.try_look();
        // Paint the base after resolving preview: text-only widgets inherit it,
        // including the workspace behind an appearance chooser.
        buffer.set_style(
            whole.intersection(*buffer.area()),
            self.theme
                .on(crate::tokens::Token::Body, crate::tokens::Token::Ground),
        );
        if let Some(next) = self.toasts.expire(Instant::now()) {
            self.frames.at(next);
        }
        self.drop_stale_labels();
        self.screen = shell::Screen::default();
        let cursor = if self.workspace().is_some() {
            self.fetch_shown();
            self.seek();
            self.draw_session(whole, buffer)
        } else {
            self.draw_other(whole, buffer)
        };
        let over = self.toasts.draw(&self.theme, whole, buffer);
        let mut links = std::mem::take(&mut self.screen.links);
        // The cells of a link that something was drawn over are no longer
        // the link's. A dialog or the key menu takes them all: nothing
        // behind either is offered.
        let covered = self.sheet_shown()
            || self.focus.overlays().next().is_some()
            || self
                .focus
                .chord()
                .is_some_and(|chord| chord.shown_from() <= Instant::now());
        links.retain(|(run, _)| !covered && !over.iter().any(|taken| taken.intersects(*run)));
        self.note_read();
        self.ask_pictures();
        self.describe(whole);
        Drawn { cursor, links }
    }

    /// The frame just drawn as a tree. An overlay has the keyboard while it
    /// is open, so nothing under it does.
    fn describe(&mut self, whole: ratatui::layout::Rect) {
        let mut children = std::mem::take(&mut self.screen.nodes);
        let menu = children
            .iter()
            .position(|node| node.key == "key-menu")
            .map(|index| children.remove(index));
        // Each dialog says what it shows. Only the one on top has the
        // keyboard; one under it is shown and offers nothing, like the panes.
        let top = self.focus.overlays().count().saturating_sub(1);
        let mut dialogs: Vec<Node> = self
            .focus
            .overlays()
            .enumerate()
            .filter_map(|(at, over)| {
                let mut dialog = over.node(format!("dialog{at}"), over.area(whole), at == top)?;
                if at != top {
                    unfocus(&mut dialog);
                }
                Some(dialog)
            })
            .collect();
        if !dialogs.is_empty() {
            children
                .iter_mut()
                .filter(|node| self.tabs.pages.is_empty() || node.key != crate::words::shell::TABS)
                .for_each(unfocus);
        }
        children.append(&mut dialogs);
        if let Some(menu) = menu {
            children.iter_mut().for_each(unfocus);
            children.push(menu);
        }
        // A notice is over everything and takes nothing.
        children.extend(self.toasts.nodes());
        let root = Node::new(WINDOW_TITLE, Role::Window, WINDOW_TITLE)
            .at(whole)
            .with(children);
        self.root = Some(root);
    }

    /// Everything that is not a session: opening, locked, over.
    fn draw_other(&mut self, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        let retry = |app: &Self| {
            let state = app.snapshot();
            app.keymap
                .chord_for(app.table(), Action::Reconnect, &state)
                .map_or_default(|binding| chord_label(&binding.keys))
        };
        let text = match self.attached.attachment().state() {
            State::Locked => return self.login.draw(&self.theme, area, buffer),
            State::GaveUp { stage, .. } => words::gave_up(stage.label(), &retry(self)),
            State::Ended(Ended::Deleted) => words::SESSION_DELETED.to_owned(),
            State::Ended(ended @ (Ended::OtherBuild | Ended::StaleDaemon)) => {
                words::then_again(ended, &retry(self))
            }
            State::Ended(ended @ Ended::Wiped) => ended.to_string(),
            State::Opening {
                failed: Some(stage),
                ..
            } => words::trying_again(stage.label()),
            State::Opening { failed: None, .. } | State::Detached | State::Live { .. } => {
                words::OPENING.to_owned()
            }
        };
        let tabs = Rect {
            height: area.height.min(1),
            ..area
        };
        let content = Rect {
            y: area.y + tabs.height,
            height: area.height.saturating_sub(tabs.height),
            ..area
        };
        let (hits, nodes) =
            shell::bar::draw("", self.destination_labels(), &self.theme, tabs, buffer);
        for (bounds, hit) in hits {
            self.screen.add(bounds, hit);
        }
        self.screen.nodes.push(
            Node::new(
                crate::words::shell::TABS,
                Role::Strip,
                crate::words::shell::TABS,
            )
            .at(tabs)
            .with(nodes),
        );
        self.screen.stage = content;
        let cursor = if let Some(index) = self.tabs.active {
            let destination = &mut self.tabs.pages[index];
            let cursor = destination.view.draw(&self.theme, content, buffer);
            self.screen.add(content, Hit::DestinationContent);
            self.screen.nodes.push(destination.view.node(content));
            cursor
        } else {
            say(&text, &self.theme, content, buffer);
            None
        };
        let controls = self
            .focus
            .overlays()
            .next_back()
            .map(|over| over.controls(&self.keymap, &self.snapshot()));
        self.draw_layers(area, &[], cursor, controls.as_deref(), buffer)
    }

    fn draw_session(&mut self, whole: Rect, buffer: &mut Buffer) -> Option<Position> {
        let state = self.snapshot();
        let table = self.table();
        let dialog_controls = self
            .focus
            .overlays()
            .next_back()
            .filter(|over| !matches!(over, Over::Labels(_)))
            .map(|over| over.controls(&self.keymap, &state));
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
            .map(super::super::input::mode::Back::label)
            .or_else(|| self.destination().map(|_| "back"));
        let mode = self.focus.mode();
        let writing = mode == Mode::Insert && self.focus.overlays().next().is_none();
        let destination_labels = self.destination_labels();
        let destination_title = self.destination_path();
        let (workspace, current) = self.attached.attachment().shown()?;
        let stale = (!current).then_some(match self.attached.attachment().state() {
            State::GaveUp { .. } => words::DISCONNECTED,
            _ => words::RECONNECTING,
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
        // A count being typed is said beside the mode until it is used.
        let active_mode = if self.focus.chord().is_some() {
            "KEYS"
        } else {
            match self.focus.overlays().next_back() {
                Some(Over::Picker(_)) => "CHOOSE",
                Some(Over::Prompt(_)) => "ANSWER",
                Some(Over::Review(_)) => "REVIEW",
                Some(Over::Labels(_)) => "PANE",
                None => mode.label(),
            }
        };
        let mode_said = match self.focus.count() {
            Some(count) => format!("{active_mode} {count}"),
            None => active_mode.to_owned(),
        };
        let foot = Foot {
            destinations: &destination_labels,
            destination: destination_title.as_deref(),
            mode: &mode_said,
            hints: if dialog_controls.is_some() {
                &[]
            } else {
                &hints
            },
            covered: self.focus.overlays().next().is_some(),
            back: if dialog_controls.is_some() {
                None
            } else {
                back
            },
            stale,
        };
        // The shell says where the composer's cursor is; an overlay that
        // takes text has it instead.
        let now = self.began.elapsed();
        let moving = Moving {
            motions: &mut self.motions,
            now,
        };
        let (screen, cursor) =
            shell::draw(whole, buffer, view, self.show_sidebar, scene, &foot, moving);
        self.screen = screen;
        // A pane on its way owes the next frame; one in place owes none.
        if self.motions.moving(now) {
            self.frames.soon();
        }
        let strip = Strip::of(view, workspace, self.screen.stage);
        let on_screen: Vec<_> = strip.visible().collect();
        let cursor = if let Some(index) = self.tabs.active {
            let destination = &mut self.tabs.pages[index];
            let area = self.screen.stage;
            let cursor = destination.view.draw(&self.theme, area, buffer);
            self.screen.add(area, Hit::DestinationContent);
            self.screen.nodes.push(destination.view.node(area));
            cursor
        } else {
            self.draw_offers(cursor, buffer);
            cursor
        };
        self.draw_layers(
            whole,
            &on_screen,
            cursor,
            dialog_controls.as_deref(),
            buffer,
        )
    }

    fn draw_layers(
        &mut self,
        whole: Rect,
        on_screen: &[(PaneId, Rect)],
        mut cursor: Option<Position>,
        dialog_controls: Option<&[(String, &'static str)]>,
        buffer: &mut Buffer,
    ) -> Option<Position> {
        let state = self.snapshot();
        let top = self.focus.overlays().count().saturating_sub(1);
        for (index, over) in self.focus.overlays_mut().enumerate() {
            let area = over.area(whole);
            if let Over::Labels(labels) = over {
                labels.draw(on_screen, &self.theme, buffer);
                continue;
            }
            // Each active layer is clear; the context it covers recedes.
            if !matches!(over, Over::Picker(picker) if picker.previews()) {
                buffer.set_style(whole, self.theme.weight(Modifier::DIM));
            }
            cursor = over.draw(&self.theme, area, buffer);
            if index == top {
                if let Some(controls) = dialog_controls {
                    crate::overlay::controls::draw(controls, &self.theme, area, buffer);
                }
            }
            self.screen.add(area, Hit::Overlay);
        }
        if let Some(chord) = self.focus.chord() {
            if self.sheet_open() {
                if !self.sheet_shown() {
                    self.frames.at(chord.shown_from());
                    return cursor;
                }
                buffer.set_style(whole, self.theme.weight(Modifier::DIM));
                let now = self.began.elapsed();
                let area = self.sheet.layout(whole, &state, now);
                let node = self
                    .sheet
                    .draw(&state, &self.keymap, &self.theme, area, buffer);
                if self.sheet.moving(now) {
                    self.frames.soon();
                }
                self.screen.add(node.bounds, Hit::Menu);
                self.screen.nodes.push(node);
                return None;
            }
            if chord.shown_from() <= Instant::now() {
                let pages = key_menu::draw(
                    chord,
                    self.menu_page,
                    &self.keymap,
                    &state,
                    &self.theme,
                    whole,
                    buffer,
                );
                self.menu_page = pages.shown;
                // A press on the menu is the menu's: nothing under it
                // takes it. One beside it lands where it is.
                self.screen.add(pages.area, Hit::Menu);
                self.screen.nodes.push(pages.node);
                cursor = None;
            } else {
                self.frames.at(chord.shown_from());
            }
        }
        cursor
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
