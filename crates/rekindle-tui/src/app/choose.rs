//! What is chosen in a list, a picker, a page or a prompt, and what that
//! asks for.

use std::sync::Arc;

use rekindle_client::attach;
use rekindle_ipc::protocol::{
    CommunityRequest, IpcRequest, PinRequest, RichRequest, WorkspaceRequest,
};
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::session::{Op, SessionName};
use rekindle_workspace::target::Target;
use rekindle_workspace::workspace::Change;

use super::App;
use crate::input::action::{Action, Place as At};
use crate::jobs::After;
use crate::overlay::page::Page;
use crate::overlay::picker::{Choice, Does, Picker};
use crate::overlay::places;
use crate::overlay::prompt::Asking;
use crate::overlay::toast::Level;
use crate::overlay::Over;
use crate::pane::list::{Item, Row};
use crate::pane::requests;
use crate::words::asking as words;
use crate::words::{Act, Moment};

impl App {
    pub(super) fn notify(&self) -> Arc<dyn Fn() + Send + Sync> {
        let more = Arc::clone(&self.more);
        Arc::new(move || more.notify_one())
    }

    pub(super) fn pick(&mut self, title: &str, rows: Vec<Row>) {
        self.pick_with(title, rows, Vec::new());
    }

    pub(super) fn search_sheet(&mut self) {
        let rows = places::actions(self.table(), &self.keymap, &self.snapshot());
        let title = crate::words::sentence(Action::Palette.label());
        let picker = Picker::new(&title, rows, self.notify());
        self.focus.open_nested(Over::Picker(Box::new(picker)));
    }

    /// A picker of `rows`, each [`Item::Entry`] doing its one of `choices`.
    pub(super) fn pick_with(&mut self, title: &str, rows: Vec<Row>, choices: Vec<Vec<Choice>>) {
        let mut picker = Picker::new(title, Vec::new(), self.notify());
        picker.listing.fill(rows, choices);
        self.focus.open(Over::Picker(Box::new(picker)));
    }

    pub(super) fn pick_about(&mut self, title: &str, choices: Vec<Choice>) {
        if choices
            .iter()
            .any(|choice| matches!(choice.does, Ok(Does::Look(_))))
        {
            self.pick_look(title, choices);
            return;
        }
        let picker = Picker::about(title, choices, self.notify());
        self.focus.open(Over::Picker(Box::new(picker)));
    }

    /// Everywhere there is to go.
    pub(super) fn pick_place(&mut self) {
        let Some((workspace, view)) = self.workspace().zip(self.view()) else {
            return;
        };
        let session = workspace.session();
        let recent: Vec<Target> = view
            .used()
            .iter()
            .skip(1)
            .filter_map(|pane| Some(session.pane(*pane)?.target.clone()))
            .collect();
        let rows = places::places(&self.store, &recent, session.id());
        self.pick(words::GO_TO, rows);
    }

    pub(super) fn choose_in_destination(&mut self, item: Item) {
        match item {
            Item::Entry(index) => {
                let Some(destination) = self.destination() else {
                    return;
                };
                let choices = destination.view.listing.choices(index).to_vec();
                match <[Choice; 1]>::try_from(choices) {
                    Ok([choice]) => self.take_choice(choice),
                    Err(choices) => {
                        let selected = choices.iter().position(|choice| {
                            matches!(&choice.does, Ok(Does::Look(look)) if self.wears(look))
                        }).unwrap_or(0);
                        if let Some(destination) = self.destination_mut() {
                            destination.view.expand(index, selected);
                        }
                        self.own_keys();
                    }
                }
            }
            item => self.choose(item, false),
        }
    }

    pub(super) fn act_in_destination(&mut self, action: Action) -> bool {
        let Some(destination) = self.destination_mut() else {
            return false;
        };
        if matches!(action, Action::Accept | Action::Open) {
            if let Some(item) = destination.view.listing.chosen() {
                self.choose_in_destination(item);
            }
            return true;
        }
        destination.view.apply(action)
    }

    // ── What has the keys ────────────────────────────────────────────

    /// Run `action` in what is shown over the panes. Returns whether it was
    /// for that.
    pub(super) fn act_in_overlay(&mut self, action: Action) -> bool {
        let Some(over) = self.focus.top() else {
            return false;
        };
        match over {
            Over::Picker(picker) => match action {
                Action::Accept | Action::AcceptBeside => {
                    if let Some(item) = picker.chosen() {
                        self.choose_in_picker(item, action == Action::AcceptBeside);
                    }
                    true
                }
                Action::ChangeKey => {
                    match picker.chosen() {
                        Some(Item::Run(action)) => {
                            self.focus.close();
                            self.pick_shortcuts();
                            if let Some(Over::Picker(picker)) = self.focus.top() {
                                picker.listing.insert(action.name());
                            }
                        }
                        Some(item @ Item::Entry(_)) => self.choose_in_picker(item, false),
                        _ => {}
                    }
                    true
                }
                action => picker.apply(action),
            },
            Over::Prompt(prompt) => {
                if prompt.pending {
                    return true;
                }
                if action == Action::Accept {
                    if matches!(prompt.asking, Asking::ServiceError(_)) {
                        self.focus.close();
                        return true;
                    }
                    if matches!(prompt.asking, Asking::RestartDaemon) {
                        let answer = prompt.field.text.text.trim();
                        if !answer.is_empty()
                            && !answer.eq_ignore_ascii_case("y")
                            && !answer.eq_ignore_ascii_case("n")
                        {
                            prompt.error = Some(crate::words::service::YES_OR_NO.to_owned());
                            return true;
                        }
                        if answer.eq_ignore_ascii_case("y") {
                            prompt.pending = true;
                            prompt.error = None;
                            self.restart_offered = true;
                            self.jobs.restart();
                            self.refresh_pages(|page| *page == Page::Connection);
                            return true;
                        }
                    }
                    if matches!(
                        prompt.asking,
                        Asking::Link
                            | Asking::Group(_)
                            | Asking::RenameGroup(..)
                            | Asking::Timer(_)
                            | Asking::Community
                            | Asking::Everywhere
                    ) {
                        let text = prompt.field.text.text.trim().to_owned();
                        if text.is_empty() {
                            prompt.error = Some(words::NOTHING_ANSWERED.to_owned());
                            return true;
                        }
                        let asking = prompt.asking.clone();
                        prompt.pending = true;
                        prompt.error = None;
                        self.answer(asking, &text);
                        return true;
                    }
                    if matches!(prompt.asking, Asking::Key(..))
                        && prompt.field.text.text.trim().is_empty()
                    {
                        prompt.error = Some(words::NOTHING_ANSWERED.to_owned());
                        return true;
                    }
                    if let Some(Over::Prompt(mut prompt)) = self.focus.close() {
                        let return_picker = prompt.return_picker.take();
                        self.answer(prompt.asking, prompt.field.text.text.trim());
                        if let Some(Over::Prompt(retry)) = self.focus.top() {
                            retry.return_picker = return_picker;
                        } else if let Some(picker) = return_picker {
                            self.restore_shortcuts(picker);
                        }
                    }
                    return true;
                }
                if !prompt.takes_text() {
                    return true;
                }
                let edited = |editor: &mut crate::pane::editor::Editor,
                              draft: &rekindle_types::draft::Draft| {
                    editor.apply(action, draft, usize::MAX)
                };
                prompt.field.write(edited).is_some()
            }
            Over::Review(review) => {
                let verdict = review.apply(action);
                self.end_review(verdict);
                true
            }
            Over::Labels(_) => false,
        }
    }

    pub(super) fn click_overlay(&mut self, cell: (u16, u16)) {
        match self.focus.top() {
            Some(Over::Picker(picker)) => {
                if let Some(item) = picker.listing.click(cell) {
                    self.choose_in_picker(item, false);
                }
            }
            Some(Over::Review(review)) => {
                if review.click(cell) {
                    self.act(Action::Accept);
                }
            }
            _ => {}
        }
    }

    fn choose_in_picker(&mut self, item: Item, beside: bool) {
        let Item::Entry(at) = item else {
            // Going somewhere leaves the picker, which can be opened again.
            self.last_picker = self.focus.close();
            if self.sheet_open() {
                self.focus.go_back(&self.snapshot());
            }
            self.choose(item, beside);
            return;
        };
        let Some(Over::Picker(picker)) = self.focus.top() else {
            return;
        };
        let choices = picker.listing.choices(at).to_vec();
        let about = picker
            .listing
            .chosen_row()
            .map_or_default(|row| row.text.clone());
        match <[Choice; 1]>::try_from(choices) {
            Ok([choice]) => {
                if matches!(choice.does, Ok(Does::Prompt(Asking::Key(..)))) {
                    let previous = self.focus.close();
                    self.take_choice(choice);
                    if let (Some(Over::Picker(picker)), Some(Over::Prompt(prompt))) =
                        (previous, self.focus.top())
                    {
                        prompt.return_picker = Some(picker);
                    }
                    return;
                }
                // One that is refused, or that gathers more, leaves the
                // choosing open.
                if !matches!(choice.does, Err(_) | Ok(Does::Look(_) | Does::Gather(_))) {
                    self.focus.close();
                }
                self.take_choice(choice);
            }
            Err(choices) => self.pick_about(&about, choices),
        }
    }

    fn take_choice(&mut self, choice: Choice) {
        match choice.does {
            Err(why) => self.say(Level::Info, &format!("{}: {why}", choice.label)),
            Ok(Does::Ask(request)) => {
                self.ask(*request, After::Say(Act::Other.at(Moment::Worked)));
            }
            Ok(Does::Copy(text)) => self.copy(&text),
            Ok(Does::Link(to)) => self.ask_link(to),
            Ok(Does::Show(page)) => self.show(page),
            Ok(Does::Look(look)) => self.keep_look(&look),
            // Another name is begun from the one there is.
            Ok(Does::Prompt(Asking::RenameGroup(id, name))) => {
                self.prompt(Asking::RenameGroup(id, name.clone()), &name);
            }
            Ok(Does::Prompt(Asking::Key(action, table))) => {
                self.prompt(Asking::Key(action, table), "");
            }
            Ok(Does::Prompt(asking)) => self.prompt(asking, ""),
            Ok(Does::Invite(community)) => self.invite(community),
            Ok(Does::Gather(friend)) => self.gather_one(&friend),
            Ok(Does::Open(target, message)) => {
                self.focus.close_where(|_| true);
                self.open_at(target, message);
            }
        }
    }

    /// Do what choosing `item` does, wherever it was listed.
    pub(super) fn choose(&mut self, item: Item, another: bool) {
        match item {
            Item::Open(target) => self.open(target, another),
            Item::Community(id) => self.open_community(&id),
            Item::Session(id) => {
                self.leave();
                self.switch_destination(None);
                self.attached.step(attach::Event::Show(id));
            }
            Item::Fold(heading) => {
                if let Some((_, view)) = self.here() {
                    view.fold(heading);
                }
            }
            // Requests are answered where they are told in full.
            Item::Request(_) => self.show(Page::People),
            Item::Invite(group_id) => self.show(Page::Group(group_id)),
            Item::Member {
                community,
                pseudonym,
            } => self.show(Page::Member {
                community,
                pseudonym,
            }),
            Item::Run(action) => self.act(action),
            // An activity entry says what happened; its friend is the thing
            // to go to.
            Item::Entry(at) => {
                let friend = self
                    .store
                    .activity
                    .get(at)
                    .and_then(|entry| entry.kind.friend());
                if let Some(key) = friend.map(str::to_owned) {
                    self.show(Page::Friend(key));
                }
            }
        }
    }

    pub(super) fn item_menu(&mut self) {
        let state = self.snapshot();
        if state.place == At::Timeline {
            let rows = places::message(self.table(), &self.keymap, &state);
            self.pick(words::THIS_MESSAGE, rows);
        } else {
            self.open_chosen(false);
        }
    }

    /// Who wrote the message under the cursor, or who we talk to.
    pub(super) fn profile(&mut self) {
        let row = self.selection().pop();
        let page = match (self.conversation(), row) {
            (Some(of), Some(row)) => match of.community() {
                Some(community) => Page::Member {
                    community: community.to_owned(),
                    pseudonym: row.author,
                },
                None if row.own => Page::Profile,
                None => Page::Friend(row.author),
            },
            _ => Page::Profile,
        };
        self.show(page);
    }

    /// What the focused conversation is: the person, the group or the
    /// community it is with.
    pub(super) fn about_conversation(&mut self) {
        let page = match self.conversation() {
            Some(ConversationRef::Dm { peer_key }) => Page::Friend(peer_key),
            Some(ConversationRef::GroupDm { group_id }) => Page::Group(group_id),
            Some(
                ConversationRef::Channel { community, .. }
                | ConversationRef::Thread { community, .. },
            ) => Page::Community(community),
            None => return self.say(Level::Info, crate::words::refusal::NO_CONVERSATION),
        };
        self.show(page);
    }

    /// Take the answer to a prompt.
    fn answer(&mut self, asking: Asking, text: &str) {
        if text.is_empty() {
            return;
        }
        match asking {
            Asking::Search => {
                let mut found = false;
                self.on_timeline(|timeline, held| {
                    timeline.search(Some(text.to_owned()));
                    found = timeline.next_match(false, held);
                });
                if !found {
                    self.say(Level::Info, crate::words::refusal::NO_MATCH);
                }
            }
            Asking::NewSession => self.named(Asking::NewSession, text, |app, name| {
                let request = WorkspaceRequest::Create { name };
                app.ask(IpcRequest::Workspace(request), After::Session);
            }),
            Asking::RenameSession => self.named(Asking::RenameSession, text, |app, name| {
                app.change(Change::Session(Op::Rename(name)));
            }),
            Asking::React(of, place) => {
                let text = crate::pane::completion::emoji(text).unwrap_or(text);
                let request = self
                    .row(&of, &place)
                    .and_then(|row| requests::react(&of, row, text.to_owned(), &self.store));
                self.ask_if(request);
            }
            Asking::SaveFile(of, place) => {
                let path = full_path(text);
                let request = self
                    .row(&of, &place)
                    .and_then(|row| requests::download(&of, row, path));
                self.ask_if(request);
            }
            Asking::Attach(of) => {
                if let ConversationRef::Channel { community, channel } = of {
                    let request = PinRequest::AttachmentUpload {
                        community,
                        channel_id: channel,
                        path: full_path(text),
                    };
                    let request = IpcRequest::Community(CommunityRequest::Pins(request));
                    self.ask(request, After::Say(words::FILE_ON_ITS_WAY));
                }
            }
            Asking::Post(of) => self.post(of, text),
            Asking::Key(action, table) => self.bind(action, table, text),
            Asking::Link => self.use_link(text),
            Asking::Group(members) => self.make_group(text, members),
            Asking::RenameGroup(id, _) => self.rename_group(id, text),
            Asking::Timer(conversation) => self.set_timer(conversation, text),
            Asking::Community => self.make_community(text),
            Asking::Everywhere => self.search_everywhere(text),
            // Service confirmations are handled before closing their prompt.
            Asking::RestartDaemon | Asking::ServiceError(_) => {}
            // Only `y` is yes. Anything else leaves what was written, and
            // says so, since nothing else on screen would.
            Asking::ClearDraft(of) => {
                if text.trim().eq_ignore_ascii_case("y") {
                    let wanted = self.composers.empty(&of);
                    self.want(wanted);
                    self.tell_typing();
                } else {
                    self.say(Level::Info, words::KEPT_DRAFT);
                }
            }
        }
    }

    fn named(&mut self, asking: Asking, text: &str, with: impl FnOnce(&mut Self, SessionName)) {
        match SessionName::try_from(text.to_owned()) {
            Ok(name) => with(self, name),
            Err(error) => self.ask_again(asking, text, &error.to_string()),
        }
    }

    /// `text` is no answer, and `why`. The question is open again with what
    /// was written, to be put right.
    pub(super) fn ask_again(&mut self, asking: Asking, text: &str, why: &str) {
        self.prompt(asking, text);
        if let Some(Over::Prompt(prompt)) = self.focus.top() {
            prompt.error = Some(why.to_owned());
        }
    }

    fn row(
        &self,
        of: &ConversationRef,
        place: &HistoryPlace,
    ) -> Option<&crate::store::message::Message> {
        self.store.conversation(of)?.row(place)
    }

    fn ask_if(&mut self, request: Option<IpcRequest>) {
        match request {
            Some(request) => self.ask(request, After::Nothing),
            None => self.say(Level::Info, words::MESSAGE_GONE),
        }
    }

    fn post(&mut self, of: ConversationRef, text: &str) {
        let Some((title, body)) = text.split_once('|') else {
            self.ask_again(Asking::Post(of), text, words::POST_FORM);
            return;
        };
        let ConversationRef::Channel { community, channel } = of else {
            return;
        };
        let after = After::Post(community.clone());
        let request = RichRequest::CreateForumPost {
            community,
            channel_id: channel,
            title: title.trim().to_owned(),
            forum_tag: None,
            body: body.trim().to_owned(),
        };
        self.ask(
            IpcRequest::Community(CommunityRequest::Rich(request)),
            after,
        );
    }
}

/// The Host runs elsewhere, so a path is given to it whole.
fn full_path(text: &str) -> String {
    let path = match text.strip_prefix("~/") {
        Some(rest) => std::env::home_dir().map(|home| home.join(rest)),
        None => std::path::absolute(text).ok(),
    };
    path.map_or_else(|| text.to_owned(), |path| path.display().to_string())
}
