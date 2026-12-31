//! Opening the pages, filling them, and what this client itself knows of
//! what they show.

use std::sync::Arc;

use rekindle_client::ClientError;

use super::answers::reason;
use super::tabs::Destination;
use super::App;
use crate::input::action::Action;
use crate::overlay::page::{connection, Contents, Page};
use crate::overlay::page_view::PageView;
use crate::overlay::picker::{Does, Look};
use crate::overlay::toast::Level;
use crate::pane::list::Item;
use crate::words::asking as words;

impl App {
    /// Go to `page`: to its tab when it has one, else in a new one. A detail
    /// is shown in the tab of what it is a detail of.
    pub(super) fn show(&mut self, page: Page) {
        let root = page.destination();
        let at = self.tabs.pages.iter().position(|held| held.page == root);
        let index = at.unwrap_or_else(|| {
            let view = PageView::loading(root.title(), self.notify());
            self.tabs.pages.push(Destination::new(root.clone(), view));
            self.tabs.pages.len() - 1
        });
        let was_here = self.tabs.active == Some(index);
        self.activate_destination(&root);
        if at.is_none() {
            self.load_page(&root);
        }
        // A tab gone back to is as it was left. Asked for from inside it,
        // its first page is what is asked for.
        if page == root && !was_here {
            return;
        }
        let notify = self.notify();
        let view = |page: &Page| PageView::loading(page.title(), notify);
        let shown = page.clone();
        if self.tabs.pages[index].descend(page, view) {
            self.load_page(&shown);
        }
        self.own_keys();
        self.frames.soon();
    }

    /// Fill `page` with what this client has of it at once, and ask the Host
    /// for the rest.
    fn load_page(&mut self, page: &Page) {
        if let Some(contents) = page.local() {
            self.fill_page(page, Ok(contents));
        }
        if !page.asks_host() {
            return;
        }
        match self.attached.host() {
            Ok(client) => {
                let client = Arc::clone(client);
                self.jobs.page(&client, page.clone());
            }
            Err(blocked) => {
                if *page == Page::Connection {
                    // Local diagnosis and repair controls do not require a running service.
                    return;
                }
                let why = blocked.to_string();
                self.page_failed(page, &why);
            }
        }
    }

    /// Fill again every page open that `changes` names.
    pub(super) fn refresh_pages(&mut self, changes: impl Fn(&Page) -> bool) {
        let mut pages: Vec<Page> = Vec::new();
        for page in self.tabs.pages.iter().flat_map(Destination::pages) {
            if changes(page) && !pages.contains(page) {
                pages.push(page.clone());
            }
        }
        let host = self.attached.host().map(Arc::clone).ok();
        for page in pages {
            // What is this client's own is shown again only where the Host
            // will not answer with all of it.
            let asks = host.as_ref().filter(|_| page.asks_host());
            match (asks, page.local()) {
                (Some(client), _) => self.jobs.page(client, page),
                (None, Some(contents)) => self.fill_page(&page, Ok(contents)),
                (None, None) => {}
            }
        }
    }

    /// Show what came for `page` wherever it is open.
    pub(super) fn fill_page(&mut self, page: &Page, contents: Result<Contents, ClientError>) {
        let mut contents = match contents {
            Ok(contents) => contents,
            Err(error) => return self.page_failed(page, &reason(&error)),
        };
        self.own_values(page, &mut contents);
        for tab in &mut self.tabs.pages {
            if tab.page == *page && page.is_of_someone() {
                tab.name = Some(contents.title.clone());
            }
            for (_, view) in tab.views_mut().filter(|(held, _)| *held == page) {
                view.show(contents.clone());
            }
        }
        self.frames.soon();
    }

    /// `page` did not come. One that was shown stays, and that it is not of
    /// now is said.
    pub(super) fn page_failed(&mut self, page: &Page, why: &str) {
        let mut kept = false;
        for tab in &mut self.tabs.pages {
            for (_, view) in tab.views_mut().filter(|(held, _)| *held == page) {
                kept |= view.fail(why);
            }
        }
        if kept {
            self.say(Level::Warning, &words::not_updated(why));
        }
        self.frames.soon();
    }

    /// Add what this client knows of `page` and the Host does not.
    fn own_values(&self, page: &Page, contents: &mut Contents) {
        match page {
            Page::Settings => self.values_worn(contents),
            Page::Connection => {
                let state = self.attached.attachment().state();
                if let Some(mut recovery) = connection::recovery(
                    state,
                    self.jobs.is_restarting(),
                    self.jobs.restart_report.as_deref(),
                ) {
                    if let Some(evidence) = self.attached.failure() {
                        recovery.fact(crate::words::service::BUILDS, "", Some(evidence));
                    }
                    *contents = recovery;
                    return;
                }
                let mut rows = connection::here(state, &self.store.network);
                rows.append(&mut contents.rows);
                rows.extend(connection::terminal());
                contents.rows = rows;
                // These go on under the heading of the terminal.
                self.facts_here(contents);
                connection::restart_control(
                    contents,
                    self.jobs.is_restarting(),
                    self.jobs.restart_report.as_deref(),
                );
            }
            Page::People
            | Page::Servers
            | Page::Friend(_)
            | Page::Member { .. }
            | Page::Community(_)
            | Page::Group(_)
            | Page::Profile
            | Page::FriendQr => {}
        }
    }

    /// What is known of the terminal, with the evidence, and what this
    /// client holds.
    fn facts_here(&self, contents: &mut Contents) {
        for (what, value, evidence) in &self.terminal_facts {
            contents.fact(what, value, Some(evidence));
        }
        let kind = words::polarity(self.theme.is_light());
        let missed = words::theme_misses(self.theme.missed());
        contents.fact(self.theme.title(), kind, missed.as_deref());
        let (waiting, dropped) = self.store.early();
        contents.note(&words::early(waiting, dropped));
        contents.note(&words::pictures(self.store.pictures.len()));
    }

    /// Beside each setting, what it is now.
    fn values_worn(&self, contents: &mut Contents) {
        for row in &mut contents.rows {
            match &row.item {
                Some(Item::Run(Action::Themes)) => self.theme.title().clone_into(&mut row.right),
                Some(Item::Entry(index)) => {
                    let worn = contents.choices[*index].iter().find(
                        |choice| matches!(&choice.does, Ok(Does::Look(look)) if self.wears(look)),
                    );
                    if let Some(worn) = worn {
                        row.right.clone_from(&worn.label);
                    }
                }
                _ => {}
            }
        }
    }

    /// Go to the setting `action` names, its choices open under it.
    pub(super) fn pick_preference(&mut self, action: Action) {
        self.show(Page::Settings);
        let item = self.destination().and_then(|tab| {
            tab.view.setting(|does| {
                matches!(
                    (action, does),
                    (Action::PanelStyle, Does::Look(Look::Chrome(_)))
                        | (Action::Motion, Does::Look(Look::Animations(_)))
                )
            })
        });
        if let Some(item) = item {
            self.choose_in_destination(item);
        }
    }
}
