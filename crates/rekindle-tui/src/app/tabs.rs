//! The pages open as tabs of this client. They are its own: no session holds
//! them, and they stand beside a session's tabs and outlive its loss.

use rekindle_types::attention::Unread;

use super::App;
use crate::input::keymap::Table;
use crate::input::mode::{Focus, Mode};
use crate::overlay::page::Page;
use crate::overlay::page_view::PageView;
use crate::overlay::Over;
use crate::shell::{bar::Label, Hit};

/// One tab, and the way down into it.
pub(super) struct Destination {
    /// What the tab is for. It never changes.
    pub page: Page,
    /// The page shown in it now: `page`, or a detail of it.
    pub location: Page,
    /// The root view while its single detail region is open.
    pub back: Vec<(Page, PageView)>,
    /// Sibling details retain state without adding navigation depth.
    details: Vec<(Page, PageView)>,
    pub view: PageView,
    /// Whose profile it is, once that is known.
    pub name: Option<String>,
    /// What was open over it when another tab was gone to.
    focus: Option<Focus<Over>>,
}

impl Destination {
    pub fn new(page: Page, view: PageView) -> Self {
        Self {
            location: page.clone(),
            page,
            back: Vec::new(),
            details: Vec::new(),
            view,
            name: None,
            focus: None,
        }
    }

    /// Go down into `page`, or back up to it when it is above.
    pub fn descend(&mut self, page: Page, view: impl FnOnce(&Page) -> PageView) -> bool {
        if self.location == page {
            return false;
        }
        if page == self.page {
            return !self.ascend();
        }
        let cached = self.details.iter().position(|(held, _)| *held == page);
        let load = cached.is_none();
        let next = cached.map_or_else(|| view(&page), |index| self.details.remove(index).1);
        let view = std::mem::replace(&mut self.view, next);
        let location = std::mem::replace(&mut self.location, page);
        if location == self.page {
            self.back.push((location, view));
        } else {
            self.details.push((location, view));
        }
        load
    }

    /// Go up one page. Returns whether there was one.
    pub fn ascend(&mut self) -> bool {
        let Some((page, view)) = self.back.pop() else {
            return false;
        };
        let previous = std::mem::replace(&mut self.view, view);
        let location = std::mem::replace(&mut self.location, page);
        self.details.push((location, previous));
        true
    }

    /// Every page held, with its view.
    pub fn views_mut(&mut self) -> impl Iterator<Item = (&Page, &mut PageView)> {
        std::iter::once((&self.location, &mut self.view))
            .chain(self.back.iter_mut().map(|(page, view)| (&*page, view)))
            .chain(self.details.iter_mut().map(|(page, view)| (&*page, view)))
    }

    pub fn pages(&self) -> impl Iterator<Item = &Page> {
        std::iter::once(&self.location)
            .chain(self.back.iter().map(|(page, _)| page))
            .chain(self.details.iter().map(|(page, _)| page))
    }

    fn title(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| self.page.title().to_owned())
    }
}

#[derive(Default)]
pub(super) struct Tabs {
    pub pages: Vec<Destination>,
    pub active: Option<usize>,
    /// What had the keys in the session when a page was gone to.
    workspace: Option<Focus<Over>>,
}

impl App {
    /// Complete a form in its owning tab, without moving focus to a late reply.
    pub(super) fn finish_submitted(&mut self, id: u64, error: Option<&str>) {
        fn finish(focus: &mut Focus<Over>, id: u64, error: Option<&str>) {
            if let Some(error) = error {
                for over in focus.overlays_mut() {
                    if let Over::Prompt(prompt) = over {
                        if prompt.id == id {
                            prompt.pending = false;
                            prompt.error = Some(error.to_owned());
                        }
                    }
                }
            } else {
                focus.close_where(|over| matches!(over, Over::Prompt(prompt) if prompt.id == id));
            }
        }
        finish(&mut self.focus, id, error);
        for focus in self
            .tabs
            .pages
            .iter_mut()
            .filter_map(|tab| tab.focus.as_mut())
            .chain(self.tabs.workspace.iter_mut())
        {
            finish(focus, id, error);
        }
        self.frames.soon();
    }

    pub(super) fn destination(&self) -> Option<&Destination> {
        self.tabs.pages.get(self.tabs.active?)
    }

    pub(super) fn destination_mut(&mut self) -> Option<&mut Destination> {
        self.tabs.pages.get_mut(self.tabs.active?)
    }

    pub(super) fn destination_labels(&self) -> Vec<Label> {
        self.tabs
            .pages
            .iter()
            .enumerate()
            .map(|(index, held)| Label {
                hit: Hit::Destination(held.page.clone()),
                text: held.title(),
                unread: Unread::default(),
                current: self.tabs.active == Some(index),
            })
            .collect()
    }

    /// The path to the page shown, for the last line.
    pub(super) fn destination_path(&self) -> Option<String> {
        let held = self.destination()?;
        let mut parts = vec![held.title()];
        if held.location != held.page {
            parts.push(held.location.title().to_owned());
        }
        Some(parts.join(crate::words::shell::PATH_BETWEEN))
    }

    /// The keys of a page are its own, and of its search those of any search.
    /// Said again whenever either can have changed, so that what is drawn and
    /// what a key does come from one answer.
    pub(super) fn own_keys(&mut self) {
        let table = self.destination().map(|held| {
            if held.view.searching() {
                Table::Picker
            } else {
                Table::Page
            }
        });
        self.focus.surface_table(table);
    }

    /// Go to the tab of `page`, which is one step to go back.
    pub(super) fn activate_destination(&mut self, page: &Page) {
        let from = self.place();
        self.switch_destination(Some(page));
        if let (Some(from), Some(to)) = (from, self.place()) {
            self.jumps.record(from, to);
        }
    }

    /// Show the tab of `page`, or the session for `None`, and remember no
    /// jump. Everything open over a tab stays with it, half-typed or not. A
    /// review is the Host's question to the person: it goes where they go.
    pub(super) fn switch_destination(&mut self, page: Option<&Page>) {
        let next = match page {
            Some(page) => {
                let Some(at) = self.tabs.pages.iter().position(|held| held.page == *page) else {
                    return;
                };
                Some(at)
            }
            None => None,
        };
        if self.tabs.active == next {
            return;
        }
        let reviews = self
            .focus
            .take_where(|over| matches!(over, Over::Review(_)));
        let left = std::mem::replace(&mut self.focus, Focus::new(Mode::Normal));
        match self.tabs.active {
            Some(index) => self.tabs.pages[index].focus = Some(left),
            None => self.tabs.workspace = Some(left),
        }
        self.tabs.active = next;
        let held = match next {
            Some(index) => self.tabs.pages[index].focus.take(),
            None => self.tabs.workspace.take(),
        };
        if let Some(held) = held {
            self.focus = held;
        }
        for review in reviews {
            self.focus.open(review);
        }
        self.own_keys();
        self.tell_typing();
        self.frames.soon();
    }

    /// Escape on a page: out of its search, then up from a detail, then to
    /// where the person came from. The tab stays, as it is.
    pub(super) fn back_destination(&mut self) -> bool {
        let Some(held) = self.destination_mut() else {
            return false;
        };
        if held.view.stop_search() || held.view.collapse() || held.ascend() {
            self.own_keys();
            self.frames.soon();
            return true;
        }
        self.leave_destination();
        true
    }

    /// Close the tab shown and go back to where the person came from.
    pub(super) fn close_destination(&mut self) -> bool {
        let Some(index) = self.tabs.active else {
            return false;
        };
        let page = self.tabs.pages[index].page.clone();
        self.leave_destination();
        self.close_tab_of(&page);
        true
    }

    /// Close the tab of `page`, wherever the person is.
    pub(super) fn close_tab_of(&mut self, page: &Page) {
        let Some(index) = self.tabs.pages.iter().position(|held| held.page == *page) else {
            return;
        };
        if self.tabs.active == Some(index) {
            self.leave_destination();
        }
        self.tabs.pages.remove(index);
        if let Some(active) = &mut self.tabs.active {
            if *active > index {
                *active -= 1;
            }
        }
        self.frames.soon();
    }

    /// Back along the one history; to the session where that has nothing.
    fn leave_destination(&mut self) {
        let before = self.tabs.active;
        self.jump(false);
        if self.tabs.active == before {
            self.switch_destination(None);
        }
    }
}
