use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use futures_util::StreamExt as _;
use parking_lot::Mutex;
use tokio::sync::mpsc::unbounded_channel;
use tokio::sync::Notify;

use super::{Events, Follow, Tended};
use crate::term::reply::Reply;
use crate::term::watch::GATHER_FOR;

const DARK: ([u8; 3], [u8; 3]) = ([230, 230, 230], [10, 10, 10]);
const LIGHT: ([u8; 3], [u8; 3]) = ([20, 20, 20], [250, 250, 250]);

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn both(follow: &mut Follow, (text, ground): ([u8; 3], [u8; 3]), now: Duration) -> bool {
    let first = follow.said(&Reply::Foreground(text), now);
    follow.said(&Reply::Background(ground), now) || first
}

#[test]
fn colours_are_news_only_when_they_are_not_the_ones_told() {
    let mut follow = Follow::new(Some(DARK), ms(0));
    assert!(!both(&mut follow, DARK, ms(10)), "the same colours");
    assert_eq!(follow.tend(ms(10)), (false, Tended::default()));
    assert!(both(&mut follow, LIGHT, ms(20)));
    let (ask, tended) = follow.tend(ms(20));
    assert!(!ask);
    assert_eq!(tended.colours, Some(LIGHT));
    // Told once.
    assert_eq!(follow.tend(ms(30)).1.colours, None);
    assert!(!both(&mut follow, LIGHT, ms(40)));
}

#[test]
fn half_an_answer_is_no_answer() {
    let mut follow = Follow::new(None, ms(0));
    assert!(!follow.said(&Reply::Foreground(LIGHT.0), ms(0)));
    assert_eq!(follow.tend(ms(0)).1.colours, None);
    assert!(follow.said(&Reply::Background(LIGHT.1), ms(1)));
    assert_eq!(follow.tend(ms(1)).1.colours, Some(LIGHT));
}

#[test]
fn the_terminals_notice_asks_once_after_the_gathering_and_owes_no_wake_after() {
    let mut follow = Follow::new(Some(DARK), ms(0));
    assert!(follow.said(&Reply::ColoursChanged, ms(100)));
    assert!(follow.said(&Reply::ColoursChanged, ms(150)));
    let (ask, tended) = follow.tend(ms(150));
    assert!(!ask, "not before the gathering ends");
    assert_eq!(tended.wake, Some(GATHER_FOR.saturating_sub(ms(50))));
    let (ask, tended) = follow.tend(ms(100) + GATHER_FOR);
    assert!(ask);
    assert_eq!(tended.wake, None, "an idle terminal owes nothing");
    assert_eq!(follow.tend(ms(10_000)), (false, Tended::default()));
}

#[test]
fn what_the_terminal_says_of_other_things_is_nothing_to_do() {
    let mut follow = Follow::new(None, ms(0));
    for reply in [
        Reply::Fence,
        Reply::Keyboard,
        Reply::Graphics,
        Reply::CellPixels(8, 16),
        Reply::Mode {
            mode: 2026,
            known: true,
        },
    ] {
        assert!(!follow.said(&reply, ms(0)), "{reply:?}");
    }
}

#[tokio::test]
async fn keys_come_out_in_order_and_replies_never_do() {
    let (bytes, reads) = unbounded_channel();
    let (size, sizes) = unbounded_channel();
    let follow = Arc::new(Mutex::new(Follow::new(Some(DARK), ms(0))));
    let woke = Arc::new(Notify::new());
    let mut events = Events::new(
        b"a",
        reads,
        sizes,
        Arc::clone(&follow),
        Arc::clone(&woke),
        Instant::now(),
    );
    let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    assert_eq!(
        events.next().await.unwrap().unwrap(),
        key(KeyCode::Char('a'))
    );
    let said = b"\x1b]10;rgb:1414/1414/1414\x07\x1b]11;rgb:fafa/fafa/fafa\x07b".to_vec();
    bytes.send(Ok((said, false))).unwrap();
    assert_eq!(
        events.next().await.unwrap().unwrap(),
        key(KeyCode::Char('b'))
    );
    // The session was told, and finds the colours.
    woke.notified().await;
    assert_eq!(follow.lock().tend(ms(0)).1.colours, Some(LIGHT));
    size.send((100, 30)).unwrap();
    assert_eq!(
        events.next().await.unwrap().unwrap(),
        Event::Resize(100, 30)
    );
    drop(bytes);
    assert!(events.next().await.is_none(), "the terminal is gone");
}
