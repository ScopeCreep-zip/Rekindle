//! Well-formed ids for tests.

use crate::session::SessionId;
use crate::target::{Channel, Community, Group, Peer, Thread};

fn made<T: TryFrom<String>>(text: String) -> T {
    let shown = text.clone();
    T::try_from(text).unwrap_or_else(|_| panic!("a malformed test id: {shown}"))
}

fn repeated(digit: char, length: usize) -> String {
    std::iter::repeat_n(digit, length).collect()
}

pub(crate) fn community(letter: char) -> Community {
    made(format!("VLD0:{}", repeated(letter, 43)))
}

pub(crate) fn channel(digit: char) -> Channel {
    made(repeated(digit, 32))
}

pub(crate) fn thread(digit: char) -> Thread {
    made(repeated(digit, 32))
}

pub(crate) fn peer(digit: char) -> Peer {
    made(repeated(digit, 64))
}

pub(crate) fn group(digit: char) -> Group {
    made(repeated(digit, 32))
}

pub(crate) fn session_id(digit: char) -> SessionId {
    made(repeated(digit, 32))
}
