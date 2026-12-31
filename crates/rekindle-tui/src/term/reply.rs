//! What a terminal says back. A reply is never input: the bytes that are
//! replies are taken out here, and every other byte is what the person
//! typed meanwhile, kept in order for the event loop.

/// One thing the terminal reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// OSC 10: the terminal's own text colour.
    Foreground([u8; 3]),
    /// OSC 11: the terminal's own ground.
    Background([u8; 3]),
    /// DECRQSS: the graphic rendition in force, as the terminal wrote it.
    Rendition(String),
    /// The keyboard protocol's current flags: the terminal knows it.
    Keyboard,
    /// DECRPM for a private mode, and whether the terminal knows the mode.
    Mode { mode: u16, known: bool },
    /// The size of one cell in pixels, width then height.
    CellPixels(u16, u16),
    /// XTVERSION: the terminal's name and version.
    Version(String),
    /// The kitty graphics protocol answered.
    Graphics,
    /// Primary device attributes: the fence every terminal answers.
    Fence,
    /// The terminal's own notice that its colours changed (mode 2031).
    ColoursChanged,
}

/// What a run of bytes from the terminal held.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Scanned {
    pub replies: Vec<Reply>,
    /// Everything that was not a reply, in the order it came.
    pub typed: Vec<u8>,
    /// How many bytes were understood. The rest is the start of a sequence
    /// that has not all arrived.
    pub taken: usize,
}

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;

/// Where a string sequence's body ends and where the byte after its
/// terminator is, `None` while the terminator has not arrived.
fn string_end(bytes: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut at = from;
    while let Some(byte) = bytes.get(at) {
        match (*byte, bytes.get(at + 1)) {
            (BEL, _) => return Some((at, at + 1)),
            (ESC, Some(b'\\')) => return Some((at, at + 2)),
            (ESC, None) => return None,
            _ => at += 1,
        }
    }
    None
}

/// Where a control sequence ends: the index after its final byte.
fn csi_end(bytes: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(byte) = bytes.get(at) {
        if (0x40..=0x7e).contains(byte) {
            return Some(at + 1);
        }
        at += 1;
    }
    None
}

/// `rgb:RRRR/GGGG/BBBB` with one to four hex digits a channel.
fn colour(text: &str) -> Option<[u8; 3]> {
    let mut channels = text.strip_prefix("rgb:")?.split('/').map(|channel| {
        let digits = u32::try_from(channel.len())
            .ok()
            .filter(|n| (1..=4).contains(n))?;
        let value = u32::from_str_radix(channel, 16).ok()?;
        let full = 16u32.pow(digits) - 1;
        u8::try_from(value * 255 / full).ok()
    });
    let rgb = [channels.next()??, channels.next()??, channels.next()??];
    channels.next().is_none().then_some(rgb)
}

fn numbers(text: &str) -> Vec<u16> {
    text.split(';')
        .filter_map(|part| part.parse().ok())
        .collect()
}

fn osc(body: &str) -> Option<Reply> {
    let (number, value) = body.split_once(';')?;
    match number {
        "10" => colour(value).map(Reply::Foreground),
        "11" => colour(value).map(Reply::Background),
        _ => None,
    }
}

fn dcs(body: &str) -> Option<Reply> {
    if let Some(name) = body.strip_prefix(">|") {
        return Some(Reply::Version(name.to_owned()));
    }
    let rendition = body.strip_prefix("1$r")?.strip_suffix('m')?;
    Some(Reply::Rendition(rendition.to_owned()))
}

fn csi(body: &str) -> Option<Reply> {
    if let Some(private) = body.strip_prefix('?') {
        if private.ends_with('c') {
            return Some(Reply::Fence);
        }
        if private.ends_with('u') {
            return Some(Reply::Keyboard);
        }
        if let Some(report) = private.strip_suffix('n') {
            return matches!(numbers(report).as_slice(), [997, _]).then_some(Reply::ColoursChanged);
        }
        let report = numbers(private.strip_suffix("$y")?);
        return match report.as_slice() {
            // 0 is "not recognised"; every other value names a state.
            [mode, state] => Some(Reply::Mode {
                mode: *mode,
                known: *state != 0,
            }),
            _ => None,
        };
    }
    match numbers(body.strip_suffix('t')?).as_slice() {
        [6, height, width] => Some(Reply::CellPixels(*width, *height)),
        _ => None,
    }
}

/// Take the replies out of `bytes`.
pub fn scan(bytes: &[u8]) -> Scanned {
    let mut scanned = Scanned::default();
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        if *byte != ESC {
            scanned.typed.push(*byte);
            at += 1;
            scanned.taken = at;
            continue;
        }
        let (reply, end) = match bytes.get(at + 1) {
            None => break,
            Some(b']' | b'P' | b'_') => {
                let Some((body_end, end)) = string_end(bytes, at + 2) else {
                    break;
                };
                let body = bytes
                    .get(at + 2..body_end)
                    .and_then(|body| std::str::from_utf8(body).ok())
                    .unwrap_or_default();
                let reply = match bytes.get(at + 1) {
                    Some(b']') => osc(body),
                    Some(b'P') => dcs(body),
                    _ => body.starts_with('G').then_some(Reply::Graphics),
                };
                (reply, end)
            }
            Some(b'[') => {
                let Some(end) = csi_end(bytes, at + 2) else {
                    break;
                };
                let body = bytes
                    .get(at + 2..end)
                    .and_then(|body| std::str::from_utf8(body).ok())
                    .unwrap_or_default();
                (csi(body), end)
            }
            // An escape that opens nothing we are asked about: a key.
            Some(_) => (None, at + 1),
        };
        match reply {
            Some(reply) => scanned.replies.push(reply),
            None => scanned
                .typed
                .extend_from_slice(bytes.get(at..end).unwrap_or_default()),
        }
        at = end;
        scanned.taken = at;
    }
    scanned
}

#[cfg(test)]
#[path = "reply_tests.rs"]
mod tests;
