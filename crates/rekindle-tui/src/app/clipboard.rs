//! Text that is copied: where it goes, and when it is taken away again.

use std::time::Duration;

use tokio::time::Instant;

use super::App;
use crate::overlay::toast::Level;
use crate::term::{Copied, NotCopied};
use crate::words::{copying, Act, Moment};

/// How long copied text stays in the clipboard.
const CLIPBOARD: Duration = Duration::from_secs(30);

impl App {
    pub(super) fn copy(&mut self, text: &str) {
        let copied = match &mut self.clipboard {
            Some(clipboard) => clipboard.set_text(text),
            None => arboard::Clipboard::new().and_then(|mut clipboard| {
                let copied = clipboard.set_text(text);
                self.clipboard = Some(clipboard);
                copied
            }),
        };
        if copied.is_ok() {
            self.clear_clipboard = Some(Instant::now() + CLIPBOARD);
            self.say(Level::Done, copying::KEPT_HALF_A_MINUTE);
        } else {
            // No clipboard of the system's here (over SSH, on a console):
            // the terminal may carry it. The loop sends it and says so.
            self.through_terminal = Some(text.to_owned());
            self.frames.soon();
        }
    }

    /// Say what became of a copy sent through the terminal. No terminal
    /// says whether it took one, and one sent that way cannot be emptied.
    pub(super) fn copied(&mut self, copied: &Copied) {
        let why = match copied {
            Copied::Sent => return self.say(Level::Done, copying::THROUGH_TERMINAL),
            Copied::Refused(NotCopied::TooLarge) => copying::TOO_LARGE,
            Copied::Refused(NotCopied::Unwritable) => copying::NOT_TAKEN,
            Copied::NoClipboard => {
                return self.say(Level::Warning, Act::Copy.at(Moment::BrokeOff));
            }
        };
        let refused = Act::Copy.at(Moment::Refused);
        self.say(Level::Warning, &format!("{refused}: {why}"));
    }

    pub(super) fn empty_clipboard(&mut self) {
        if self.clear_clipboard.take().is_some() {
            if let Some(clipboard) = &mut self.clipboard {
                // Another program may hold it by now.
                let _ = clipboard.clear();
            }
        }
    }
}
