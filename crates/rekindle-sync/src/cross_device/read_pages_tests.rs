use rekindle_types::epoch::{Epoch, StreamPlace};

use super::*;

fn channel(community: &str) -> ConversationRef {
    ConversationRef::channel(community, "ch")
}

fn place(seq: u64) -> StreamPlace {
    StreamPlace {
        epoch: Epoch::restored(1),
        seq,
    }
}

/// `conversation` with Ann's messages of these numbers seen.
fn entry(conversation: ConversationRef, seen: impl IntoIterator<Item = u64>) -> ReadStateEntry {
    let mut position = ReadPosition::default();
    position
        .read(seen.into_iter().map(|seq| ("ann", place(seq))))
        .expect("numbers from 1");
    ReadStateEntry {
        conversation,
        position,
    }
}

/// The phone saw 1 and 3, the laptop 1 and 2: nobody saw 4, and a merge by
/// the highest number would have lost that 2 was seen by one alone.
#[test]
fn a_page_joins_what_each_device_saw() {
    let dm = ConversationRef::dm("ann");
    let phone = [entry(channel("c1"), [1, 3])];
    let laptop = [
        entry(channel("c1"), [1, 2]),
        entry(channel("c2"), [1]),
        entry(dm.clone(), [4]),
    ];
    let merged = merge_read_page(&phone, &laptop);
    assert_eq!(merged.len(), 3);
    assert!(merged.contains(&entry(channel("c1"), [1, 2, 3])));
    assert!(merged.contains(&entry(dm, [4])));
    assert_eq!(merge_read_page(&laptop, &phone), merged);
    assert_eq!(merge_read_page(&merged, &phone), merged, "nothing to write");
}

#[test]
fn a_conversation_marked_unread_on_one_device_stays_unread() {
    let read = entry(channel("c1"), [1, 2, 3]);
    let mut unread = read.clone();
    unread
        .position
        .mark_unread(Epoch::restored(9), [("ann", place(3))]);
    assert_eq!(merge_read_page(&[read], &[unread.clone()]), [unread]);
}

/// Every second message was seen, so each is a run of its own.
#[test]
fn a_page_too_long_leaves_out_the_longest_entry() {
    let long = entry(channel("c1"), (1..10_000).step_by(2));
    let short = entry(channel("c2"), [1]);
    let (page, left_out) = encode_read_page(vec![long, short.clone()]).unwrap();
    assert_eq!(left_out, 1);
    let read: Vec<ReadStateEntry> = serde_json::from_slice(&page).unwrap();
    assert_eq!(read, [short]);
}

#[test]
fn the_same_id_in_two_communities_is_two_conversations() {
    let pages: std::collections::HashSet<u32> = (0..200)
        .map(|n| read_page_of(&channel(&format!("c{n}"))))
        .collect();
    assert!(pages.iter().all(|page| READ_PAGES.contains(page)));
    assert!(pages.len() > 20, "they are spread: {}", pages.len());
}
