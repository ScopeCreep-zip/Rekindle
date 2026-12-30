//! What is chosen in a list, a picker, a page, a prompt or a review, and the
//! answers of the Host to it.

use std::sync::Arc;

use rekindle_client::attach;
use rekindle_client::{ClientError, Ran};
use rekindle_ipc::protocol::{
    friend, group_dm, CommunityRequest, IpcRequest, PinRequest, RichRequest, SessionEntry,
    WorkspaceRequest,
};
use rekindle_types::config::user::KeyRules;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::intent::{HeldReview, IntentReview};
use rekindle_types::subscription_events::ConversationRef;
use rekindle_types::thread::ForumPostCreated;
use rekindle_workspace::session::{Op, SessionName};
use rekindle_workspace::target::Target;
use rekindle_workspace::workspace::Change;

use super::answers::reason;
use super::{App, NOT_SENT};
use crate::input::action::{Action, Place as At};
use crate::input::key::Key;
use crate::input::keymap::KeymapError;
use crate::jobs::After;
use crate::overlay::page::{Contents, Page};
use crate::overlay::picker::{Choice, Does, Picker};
use crate::overlay::places;
use crate::overlay::prompt::Asking;
use crate::overlay::review::{Review, Verdict};
use crate::overlay::toast::Level;
use crate::overlay::Over;
use crate::pane::list::{Item, Row};
use crate::pane::requests;
use crate::words::asking as words;
use crate::words::{Act, Moment};

/// The Host's code for a proof that was wrong: the review is still held.
const WRONG_PROOF: u32 = 401;

impl App {
    fn notify(&self) -> Arc<dyn Fn() + Send + Sync> {
        let more = Arc::clone(&self.more);
        Arc::new(move || more.notify_one())
    }

    pub(super) fn pick(&mut self, title: &str, rows: Vec<Row>) {
        let picker = Picker::new(title, rows, self.notify());
        self.focus.open(Over::Picker(Box::new(picker)));
    }

    /// A picker of `rows`, each [`Item::Entry`] doing its one of `choices`.
    pub(super) fn pick_with(&mut self, title: &str, rows: Vec<Row>, choices: Vec<Vec<Choice>>) {
        let mut picker = Picker::new(title, Vec::new(), self.notify());
        picker.fill(rows, choices);
        self.focus.open(Over::Picker(Box::new(picker)));
    }

    fn pick_about(&mut self, title: &str, choices: Vec<Choice>) {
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

    /// Show a page. What it holds comes once the Host answered.
    pub(super) fn show(&mut self, page: Page) {
        let Some(client) = self.host() else {
            return;
        };
        let mut picker = Picker::new("Loading", vec![Row::note("Loading")], self.notify());
        picker.page = Some(page.clone());
        self.focus.open(Over::Picker(Box::new(picker)));
        self.jobs.page(&client, page);
    }

    pub(super) fn fill_page(&mut self, page: &Page, contents: Result<Contents, ClientError>) {
        let mut contents = contents.unwrap_or_else(|error| Contents {
            title: crate::words::fault::DID_NOT_LOAD.to_owned(),
            rows: vec![Row::note(reason(&error))],
            choices: Vec::new(),
        });
        if *page == Page::Doctor {
            let kind = words::polarity(self.theme.is_light());
            contents.note(&format!("theme {} ({kind})", self.theme.name()));
            for missed in self.theme.missed() {
                contents.note(missed);
            }
            // What this terminal can do, each with how it is known.
            for (what, value, evidence) in &self.terminal_facts {
                contents.note(&format!("{what}: {value} ({evidence})"));
            }
            // What a bounded place holds, and what gave way at its limit.
            let (waiting, dropped) = self.store.early();
            contents.note(&words::early(waiting, dropped));
            contents.note(&words::pictures(self.store.pictures.len()));
        }
        for over in self.focus.overlays_mut() {
            if let Over::Picker(picker) = over {
                if picker.page.as_ref() == Some(page) {
                    picker.retitle(&contents.title);
                    picker.fill(contents.rows, contents.choices);
                    return;
                }
            }
        }
    }

    /// Ask again for every page open that `changes` names.
    pub(super) fn refresh_pages(&mut self, changes: impl Fn(&Page) -> bool) {
        let pages: Vec<Page> = self
            .focus
            .overlays()
            .filter_map(|over| match over {
                Over::Picker(picker) => picker.page.clone(),
                _ => None,
            })
            .filter(changes)
            .collect();
        if let Ok(client) = self.attached.host() {
            let client = Arc::clone(client);
            for page in pages {
                self.jobs.page(&client, page);
            }
        }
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
                    if let Some(Item::Run(action)) = picker.chosen() {
                        self.prompt(Asking::Key(action), "");
                    }
                    true
                }
                action => picker.apply(action),
            },
            Over::Prompt(prompt) => {
                if action == Action::Accept {
                    if let Some(Over::Prompt(prompt)) = self.focus.close() {
                        self.answer(prompt.asking, prompt.field.text.text.trim());
                    }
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

    pub(super) fn click_overlay(&mut self, y: u16) {
        if let Some(Over::Picker(picker)) = self.focus.top() {
            if let Some(item) = picker.click(y) {
                self.choose_in_picker(item, false);
            }
        }
    }

    fn choose_in_picker(&mut self, item: Item, beside: bool) {
        let Item::Entry(at) = item else {
            // Going somewhere leaves the picker, which can be opened again.
            self.last_picker = self.focus.close();
            self.choose(item, beside);
            return;
        };
        let Some(Over::Picker(picker)) = self.focus.top() else {
            return;
        };
        let (is_page, choices) = (picker.page.is_some(), picker.choices(at).to_vec());
        match <[Choice; 1]>::try_from(choices) {
            Ok([choice]) => {
                if !is_page {
                    self.focus.close();
                }
                self.take_choice(choice);
            }
            Err(choices) => self.pick_about(words::WHAT_TO_DO, choices),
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
            Ok(Does::Theme(name)) => self.use_theme(&name),
            Ok(Does::Open(target)) => {
                self.focus.close_where(|_| true);
                self.open(target, false);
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
                self.attached.step(attach::Event::Show(id));
            }
            Item::Fold(heading) => {
                if let Some((_, view)) = self.here() {
                    view.fold(heading);
                }
            }
            Item::Request(public_key) => {
                let key = || public_key.clone();
                let accept = IpcRequest::from(friend::Accept { public_key: key() });
                let refuse = IpcRequest::from(friend::Reject { public_key: key() });
                let block = IpcRequest::from(friend::Block { public_key: key() });
                let choices = vec![
                    Choice::ask(words::ACCEPT, accept),
                    Choice::ask(words::REFUSE, refuse),
                    Choice::ask(words::BLOCK_THEM, block),
                ];
                self.pick_about(words::FRIEND_REQUEST, choices);
            }
            Item::Invite(group_id) => {
                let accept = group_dm::Accept {
                    group_id: group_id.clone(),
                };
                let decline = group_dm::Decline { group_id };
                let choices = vec![
                    Choice::ask(words::JOIN_GROUP, IpcRequest::from(accept)),
                    Choice::ask(words::DECLINE, IpcRequest::from(decline)),
                ];
                self.pick_about(words::GROUP_INVITE, choices);
            }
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
                None if row.own => Page::Settings,
                None => Page::Friend(row.author),
            },
            _ => Page::Settings,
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
            Asking::NewSession => self.named(text, |app, name| {
                let request = WorkspaceRequest::Create { name };
                app.ask(IpcRequest::Workspace(request), After::Session);
            }),
            Asking::RenameSession => self.named(text, |app, name| {
                app.change(Change::Session(Op::Rename(name)));
            }),
            Asking::React(of, place) => {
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
            Asking::Key(action) => self.bind(action, text),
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

    fn named(&mut self, text: &str, with: impl FnOnce(&mut Self, SessionName)) {
        match SessionName::try_from(text.to_owned()) {
            Ok(name) => with(self, name),
            Err(error) => self.say(Level::Warning, &error.to_string()),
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
        let ConversationRef::Channel { community, channel } = of else {
            return;
        };
        let Some((title, body)) = text.split_once('|') else {
            self.say(Level::Info, words::POST_FORM);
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

    /// Give `action` another key, for as long as this client runs, and say
    /// what to write to keep it.
    fn bind(&mut self, action: Action, chord: &str) {
        let table = crate::input::keymap::Table::Normal;
        let rules = KeyRules::Always(action.name().to_owned());
        // The line to keep it with names the keys as a keymap writes them,
        // whatever way they were typed here.
        let as_written = Key::parse_chord(chord).map(|keys| {
            let written: Vec<String> = keys.into_iter().map(Key::written).collect();
            written.join(" ")
        });
        let chord = as_written.as_deref().unwrap_or(chord);
        let setting = format!("tui.keys.{}.\"{chord}\"", table.name());
        match self.keymap.bind(table, chord, &rules, true) {
            Ok(()) => {
                let keep = format!("{setting} = \"{}\"", action.name());
                self.say(Level::Done, &words::keep_key(&keep));
            }
            Err(problem) => {
                let error = KeymapError { setting, problem };
                self.say(Level::Warning, &error.to_string());
            }
        }
    }

    // ── Reviews ──────────────────────────────────────────────────────

    fn end_review(&mut self, verdict: Option<Verdict>) {
        let Some(verdict) = verdict else {
            return;
        };
        let Some(Over::Review(review)) = self.focus.close() else {
            return;
        };
        match verdict {
            Verdict::Cancelled => self.cancel_review(*review),
            Verdict::Proved(proof) => {
                if let Some(client) = self.host() {
                    let after = review.after.unwrap_or(After::Nothing);
                    self.jobs.commit(&client, review.held, proof, after);
                }
            }
        }
    }

    pub(super) fn cancel_review(&mut self, review: Review) {
        let request = IpcRequest::IntentCancel {
            intent_id: review.held.intent_id,
        };
        self.ask(request, After::Nothing);
        if let Some(after) = review.after {
            // What waited for it goes on as if it was refused.
            let refused = ClientError::Daemon {
                code: 0,
                message: NOT_SENT.to_owned(),
                remediation: None,
            };
            if let After::Draft(of, asked) = after {
                let wanted = self.composers.answered(&of, asked, Err(refused));
                self.want(wanted);
            }
        }
    }

    /// The reviews the Host holds now. One on screen that is still held stays,
    /// with whatever proof was typed.
    pub(super) fn held(&mut self, reviews: Vec<HeldReview>) {
        let is_held = |review: &IntentReview| {
            reviews
                .iter()
                .any(|held| held.review.intent_id == review.intent_id)
        };
        self.focus.close_where(|over| {
            matches!(over, Over::Review(review) if review.after.is_none() && !is_held(&review.held))
        });
        let shown = self
            .focus
            .overlays()
            .any(|over| matches!(over, Over::Review(_)));
        if let Some(next) = reviews.into_iter().next().filter(|_| !shown) {
            self.review(next.review, None);
        }
    }

    pub(super) fn answered(
        &mut self,
        after: After,
        result: Result<Ran, ClientError>,
        review: Option<Box<IntentReview>>,
    ) {
        let result = match (result, review) {
            (Err(ClientError::IntentRequired(review)), _) => {
                self.review(*review, Some(after));
                return;
            }
            (Err(ClientError::Daemon { code, message, .. }), Some(review))
                if code == WRONG_PROOF =>
            {
                self.say(Level::Warning, &message);
                self.review(*review, Some(after));
                return;
            }
            (result, _) => result,
        };
        if let After::Draft(of, asked) = after {
            let wanted = self
                .composers
                .answered(&of, asked, result.map(|ran| ran.data));
            self.want(wanted);
            return;
        }
        let ran = match result {
            Ok(ran) => ran,
            Err(error) if matches!(after, After::Unlock) => {
                self.login.refused(reason(&error));
                return;
            }
            Err(error) => {
                self.say(Level::Error, &reason(&error));
                return;
            }
        };
        if let Some(undo) = &ran.undo {
            self.say(Level::Done, &words::undo(undo.id.0));
        }
        match after {
            After::Say(text) => self.say(Level::Done, text),
            After::Voice(voice) => self.store.in_voice = voice,
            After::Thread(community) => {
                let thread = serde_json::from_value::<String>(ran.data).ok();
                self.open_thread(&community, thread);
            }
            After::Post(community) => {
                let post = serde_json::from_value::<ForumPostCreated>(ran.data).ok();
                self.open_thread(&community, post.map(|post| post.thread_id));
            }
            After::Session => {
                if let Ok(session) = serde_json::from_value::<SessionEntry>(ran.data) {
                    self.leave();
                    self.attached.step(attach::Event::Show(session.id));
                }
            }
            After::Link => match serde_json::from_value::<String>(ran.data) {
                Ok(address) => self.hand_to_browser(address),
                Err(_) => self.say(Level::Warning, crate::words::fault::NO_ADDRESS),
            },
            After::Nothing | After::Unlock | After::Draft(..) => {}
        }
        self.refresh_pages(|_| true);
    }

    fn open_thread(&mut self, community: &str, thread: Option<String>) {
        let of = thread.map(|thread| ConversationRef::thread(community, &thread));
        if let Some(target) = of.and_then(|of| Target::try_from(&of).ok()) {
            self.open(target, false);
        }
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
