use super::*;

fn badge(rank: Rank, count: u32) -> Badge {
    let count = NonZeroU32::new(count).expect("a non-zero count");
    Badge { rank, count }
}

fn messages(messages: u32) -> Unread {
    Unread {
        messages,
        ..Unread::default()
    }
}

#[test]
fn nothing_unread_is_no_badge() {
    assert_eq!(Unread::default().badge(), None);
    assert_eq!(std::iter::empty::<Unread>().sum::<Unread>().badge(), None);
}

#[test]
fn one_mention_outranks_any_number_of_messages() {
    let busy = Unread {
        direct: 9,
        ..messages(400)
    };
    let mentioned = Unread {
        mentions: 1,
        ..Unread::default()
    };
    let all: Unread = [busy, mentioned].into_iter().sum();
    assert_eq!(all.badge(), Some(badge(Rank::Mention, 1)));
}

#[test]
fn reading_the_mention_leaves_the_messages() {
    let unread = Unread {
        mentions: 1,
        ..messages(5)
    };
    let read = Unread {
        mentions: 0,
        ..unread
    };
    assert_eq!(read.badge(), Some(badge(Rank::Message, 5)));
}

#[test]
fn counts_add_up_without_starting_over() {
    assert_eq!(
        (messages(2) + messages(3)).badge(),
        Some(badge(Rank::Message, 5))
    );
    assert_eq!(messages(u32::MAX) + messages(1), messages(u32::MAX));
}
