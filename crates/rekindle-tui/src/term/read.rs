//! Bytes from the terminal into what they are: something the person did,
//! or something the terminal said. A reply never becomes a key.

use terminput::Event;

use super::reply::{scan, Reply};

/// The most bytes kept while a sequence is not whole: a paste that never
/// ends. Past it what is kept is dropped and counted, never half-read as
/// keys.
pub const MOST_PENDING: usize = 1 << 20;

const ESC: u8 = 0x1b;

/// One thing that came from the terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// What the person did.
    Event(Event),
    /// What the terminal said.
    Reply(Reply),
}

/// Bytes in, in whatever pieces they arrive; whole things out.
#[derive(Debug, Default)]
pub struct Decoder {
    /// Bytes not yet told apart: the start of a sequence.
    raw: Vec<u8>,
    /// Bytes that are the person's, not yet a whole event.
    keys: Vec<u8>,
    /// How many times what was kept was dropped for its size.
    pub dropped: u64,
}

/// Whether a mouse report names a column or a row before the first. The
/// parser subtracts one from each without looking.
fn names_cell_zero(window: &[u8]) -> bool {
    let Some(body) = window.strip_prefix(b"\x1b[") else {
        return false;
    };
    let Some((last, body)) = body.split_last() else {
        return false;
    };
    if !matches!(last, b'M' | b'm') {
        return false;
    }
    let body = body.strip_prefix(b"<").unwrap_or(body);
    let mut fields = body.split(|byte| *byte == b';');
    // The button, then the column, then the row.
    fields.next();
    fields.take(2).any(|field| {
        std::str::from_utf8(field)
            .ok()
            .and_then(|text| text.parse::<u32>().ok())
            == Some(0)
    })
}

impl Decoder {
    /// Take `bytes`. `more` says that more are known to be waiting: an
    /// escape with nothing after it and nothing waiting is the Escape key,
    /// and with more waiting it is the start of a sequence.
    pub fn feed(&mut self, bytes: &[u8], more: bool) -> Vec<Incoming> {
        self.raw.extend_from_slice(bytes);
        let scanned = scan(&self.raw);
        let mut out: Vec<Incoming> = scanned.replies.into_iter().map(Incoming::Reply).collect();
        self.keys.extend_from_slice(&scanned.typed);
        self.raw.drain(..scanned.taken.min(self.raw.len()));
        if !more && self.raw == [ESC] {
            self.keys.push(ESC);
            self.raw.clear();
        }
        self.events(more, &mut out);
        if self.raw.len() + self.keys.len() > MOST_PENDING {
            self.raw.clear();
            self.keys.clear();
            self.dropped = self.dropped.saturating_add(1);
        }
        out
    }

    /// Every whole event at the front of `keys`.
    fn events(&mut self, more: bool, out: &mut Vec<Incoming>) {
        let mut start = 0;
        'next: while start < self.keys.len() {
            for end in start + 1..=self.keys.len() {
                let Some(window) = self.keys.get(start..end) else {
                    break 'next;
                };
                // An escape alone is a key only when nothing follows it.
                if window == [ESC] && (end < self.keys.len() || more) {
                    continue;
                }
                let parsed = if names_cell_zero(window) {
                    Err(())
                } else {
                    Event::parse_from(window).map_err(drop)
                };
                match parsed {
                    Ok(Some(event)) => {
                        out.push(Incoming::Event(event));
                        start = end;
                        continue 'next;
                    }
                    // Not whole yet: one more byte.
                    Ok(None) => {}
                    // Nothing this can be: it is skipped, whole.
                    Err(()) => {
                        start = end;
                        continue 'next;
                    }
                }
            }
            break;
        }
        self.keys.drain(..start);
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
