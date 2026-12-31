//! How a sequence of ours is written, whatever it says.

use std::borrow::Cow;
use std::io::{self, Write as _};

/// `sequence` for the terminal around tmux when `through_tmux`, and as it is
/// otherwise. tmux takes what is not wrapped as meant for itself.
pub(super) fn passed(sequence: &str, through_tmux: bool) -> Cow<'_, str> {
    if through_tmux {
        let doubled = sequence.replace('\x1b', "\x1b\x1b");
        Cow::Owned(format!("\x1bPtmux;{doubled}\x1b\\"))
    } else {
        Cow::Borrowed(sequence)
    }
}

/// Write `sequence` now.
pub(super) fn send(sequence: &str) -> io::Result<()> {
    let mut out = io::stdout();
    out.write_all(sequence.as_bytes())?;
    out.flush()
}
