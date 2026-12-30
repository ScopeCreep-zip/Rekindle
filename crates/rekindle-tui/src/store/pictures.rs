//! The pictures of messages on screen, decoded once for every pane.
//! Drawing says which it lacks; they are decoded beside the loop and kept
//! here, the oldest giving way.

use std::cell::RefCell;
use std::collections::HashMap;

use rekindle_image::ImageKind;

use crate::content::picture::Picture;

/// How many pictures are kept. One that gives way is decoded again when it
/// is next on screen.
pub const MOST_PICTURES: usize = 32;

/// A picture drawing lacks: a file of a channel that is on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub community: String,
    pub channel: String,
    pub attachment: String,
    pub kind: ImageKind,
    /// The columns it may take.
    pub room: u16,
}

#[derive(Debug)]
enum Held {
    /// It is being read and decoded.
    Asked,
    Shown(Picture),
    /// It is not shown, for this reason.
    Refused(String),
}

/// What is known of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing<'a> {
    /// Nothing yet: it is asked for, or being decoded.
    Awaited,
    Shown(&'a Picture),
    Refused(&'a str),
}

#[derive(Debug, Default)]
pub struct Pictures {
    held: HashMap<String, Held>,
    /// The attachments held, the oldest first.
    order: Vec<String>,
    /// What the last frames drew without.
    wanted: RefCell<Vec<Want>>,
}

impl Pictures {
    /// How the picture of `want` stands. One that is not held is noted as
    /// wanted, once.
    pub fn of(&self, want: Want) -> Standing<'_> {
        match self.held.get(&want.attachment) {
            Some(Held::Shown(picture)) => Standing::Shown(picture),
            Some(Held::Refused(why)) => Standing::Refused(why),
            Some(Held::Asked) => Standing::Awaited,
            None => {
                let mut wanted = self.wanted.borrow_mut();
                if !wanted.iter().any(|held| held.attachment == want.attachment) {
                    wanted.push(want);
                }
                Standing::Awaited
            }
        }
    }

    /// What drawing lacked, each to be asked for once.
    pub fn take_wanted(&mut self) -> Vec<Want> {
        let wanted = std::mem::take(self.wanted.get_mut());
        for want in &wanted {
            self.keep(&want.attachment, Held::Asked);
        }
        wanted
    }

    /// The picture of `attachment` was decoded, or was not and why.
    pub fn arrived(&mut self, attachment: &str, picture: Result<Picture, String>) {
        let held = match picture {
            Ok(picture) => Held::Shown(picture),
            Err(why) => Held::Refused(why),
        };
        self.keep(attachment, held);
    }

    fn keep(&mut self, attachment: &str, held: Held) {
        if self.held.insert(attachment.to_owned(), held).is_none() {
            self.order.push(attachment.to_owned());
        }
        while self.order.len() > MOST_PICTURES {
            let oldest = self.order.remove(0);
            self.held.remove(&oldest);
        }
    }

    /// How many are kept or on their way, for the doctor.
    #[must_use]
    pub fn len(&self) -> usize {
        self.held.len()
    }
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
