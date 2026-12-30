//! Opening a link of a message. The Host reviews every one: an address
//! leaves this device for a server that then knows where it was asked
//! from. Only the address the Host answers with is handed on.

use rekindle_ipc::protocol::IpcRequest;

use super::App;
use crate::jobs::After;
use crate::overlay::picker::{Choice, Does, Picker};
use crate::overlay::toast::Level;
use crate::overlay::Over;
use crate::words::{Act, Moment};

impl App {
    /// Open the link of the message under the cursor; ask which, when it
    /// has several.
    pub(super) fn open_link(&mut self) {
        let mut text = None;
        self.on_timeline(|timeline, held| {
            text = timeline
                .selected(held)
                .and_then(|row| timeline.text(row))
                .map(str::to_owned);
        });
        let links = text.as_deref().map_or_default(crate::content::links);
        match <[String; 1]>::try_from(links) {
            Ok([only]) => self.ask_link(only),
            Err(none) if none.is_empty() => self.say(Level::Info, crate::words::refusal::NO_LINK),
            Err(several) => {
                let choices = several
                    .into_iter()
                    .map(|to| Choice::new(&to.clone(), Ok(Does::Link(to))))
                    .collect();
                let more = std::sync::Arc::clone(&self.more);
                let notify = std::sync::Arc::new(move || more.notify_one());
                let title = crate::words::asking::WHICH_LINK;
                let picker = Picker::about(title, choices, notify);
                self.focus.open(Over::Picker(Box::new(picker)));
            }
        }
    }

    /// Ask the Host to let `to` be opened. Its review comes back as any
    /// other does, and its refusal is said in its words.
    pub(super) fn ask_link(&mut self, to: String) {
        self.ask(IpcRequest::LinkOpen { url: to }, After::Link);
    }

    /// The Host let `address` through: hand it to the system's opener.
    pub(super) fn hand_to_browser(&mut self, address: String) {
        self.say(Level::Info, Act::OpenLink.at(Moment::UnderWay));
        self.jobs.open(address);
    }
}
