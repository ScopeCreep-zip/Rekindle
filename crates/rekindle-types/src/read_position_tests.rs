use super::*;

/// Number `seq` of an author's first stream.
fn at(seq: u64) -> StreamPlace {
    place(1, seq)
}

fn place(epoch: u64, seq: u64) -> StreamPlace {
    StreamPlace {
        epoch: Epoch::restored(epoch),
        seq,
    }
}

fn begun(epoch: u64) -> Epoch {
    Epoch::restored(epoch)
}

/// Each author's first stream read from 1 to a number.
fn position(epoch: u64, through: &[(&str, u64)]) -> ReadPosition {
    let runs = through.iter().map(|(author, last)| SeenRun {
        author,
        epoch: begun(1),
        first: 1,
        last: *last,
    });
    ReadPosition::restored((epoch > 0).then(|| begun(epoch)), runs).unwrap()
}

fn joined(a: &ReadPosition, b: &ReadPosition) -> ReadPosition {
    let mut out = a.clone();
    out.join(b);
    out
}

/// The failure of one number for the whole conversation: a busy author's
/// 500th message read, then a newcomer's first.
#[test]
fn a_newcomers_first_message_is_unread_however_far_others_were_read() {
    let read = position(0, &[("ann", 500)]);
    assert!(!read.covers("bea", at(1)));
    assert!(read.covers("ann", at(500)));
    assert!(!read.covers("ann", at(501)));
}

/// The failure of one number for each author.
#[test]
fn a_message_that_arrives_late_is_unread() {
    let mut read = ReadPosition::default();
    assert_eq!(read.read([("ann", at(1)), ("ann", at(3))]), Ok(true));
    assert!(!read.covers("ann", at(2)), "it was not there to be seen");
    assert_eq!(read.read([("ann", at(2))]), Ok(true));
    assert_eq!(read, position(0, &[("ann", 3)]));
}

/// Two devices of one author, or an author whose store was lost: a later epoch
/// says nothing about the messages of an earlier one.
#[test]
fn each_epoch_of_an_author_is_read_on_its_own() {
    let mut read = position(0, &[("ann", 5)]);
    assert!(!read.covers("ann", place(2, 1)), "begins again at 1");
    assert_eq!(read.read([("ann", place(2, 1))]), Ok(true));
    assert!(
        !read.covers("ann", at(6)),
        "the first device goes on writing"
    );
}

#[test]
fn reading_again_changes_nothing() {
    let mut read = position(0, &[("ann", 5)]);
    assert_eq!(read.read([("ann", at(3)), ("ann", at(5))]), Ok(false));
    assert_eq!(read, position(0, &[("ann", 5)]));
    assert!(read.read([("ann", at(0))]).is_err());
}

#[test]
fn marking_unread_takes_out_what_it_names_and_reads_nothing() {
    let mut read = position(0, &[("ann", 5), ("bea", 1)]);
    read.mark_unread(
        begun(7),
        [
            ("ann", at(4)),
            ("ann", at(5)),
            ("bea", at(1)),
            ("cal", at(1)),
        ],
    );
    assert_eq!(read, position(7, &[("ann", 3)]));
}

#[test]
fn marking_unread_wins_over_a_device_that_read_further() {
    let phone = position(0, &[("ann", 9)]);
    let mut laptop = position(0, &[("ann", 9)]);
    laptop.mark_unread(begun(7), [("ann", at(9))]);
    assert_eq!(joined(&phone, &laptop), laptop);
    assert_eq!(joined(&laptop, &phone), laptop);
}

/// With a counter for an epoch both would hold the same one, and joining them
/// would undo both.
#[test]
fn of_two_devices_that_mark_unread_the_later_one_stands() {
    let mut laptop = position(0, &[("ann", 9)]);
    let mut phone = laptop.clone();
    laptop.mark_unread(begun(7), [("ann", at(9))]);
    phone.mark_unread(begun(8), [("ann", at(2))]);
    assert_eq!(joined(&phone, &laptop), phone);
    assert_eq!(joined(&laptop, &phone), phone);
}

/// The laptop missed one message and the phone another. What either saw is
/// read on both, and what neither saw stays unread.
#[test]
fn what_either_device_saw_is_read_on_both() {
    let mut laptop = ReadPosition::default();
    let mut phone = ReadPosition::default();
    laptop
        .read([("ann", at(1)), ("ann", at(3)), ("ann", at(5))])
        .unwrap();
    phone.read([("ann", at(1)), ("ann", at(2))]).unwrap();
    assert!(laptop.join(&phone));
    for (seq, read) in [(1, true), (2, true), (3, true), (4, false), (5, true)] {
        assert_eq!(laptop.covers("ann", at(seq)), read, "{seq}");
    }
}

/// Every pair and triple of a small set of positions, so no order in which
/// devices hear from each other can leave them apart.
#[test]
fn joining_gives_one_answer_in_any_order() {
    let mut again = position(1, &[("bea", 4)]);
    again.read([("ann", place(2, 1)), ("ann", at(4))]).unwrap();
    let all = [
        position(0, &[]),
        position(0, &[("ann", 3)]),
        position(0, &[("ann", 1), ("bea", 7)]),
        position(1, &[]),
        position(1, &[("ann", 2)]),
        again,
        position(2, &[("ann", 1)]),
    ];
    for a in &all {
        assert_eq!(&joined(a, a), a, "repeating changes nothing");
        for b in &all {
            let ab = joined(a, b);
            assert_eq!(ab, joined(b, a), "{a:?} and {b:?}");
            for c in &all {
                assert_eq!(joined(&ab, c), joined(a, &joined(b, c)));
            }
        }
    }
}

#[test]
fn join_says_whether_it_changed_anything() {
    let mut read = position(1, &[("ann", 3)]);
    assert!(!read.join(&position(0, &[("ann", 9)])));
    assert!(!read.join(&position(1, &[("ann", 3)])));
    assert!(read.join(&position(1, &[("ann", 4)])));
    assert!(read.join(&position(2, &[])));
}

#[test]
fn it_is_stored_and_sent_as_its_runs() {
    let mut read = position(7, &[("ann", 3)]);
    read.read([("ann", at(9)), ("bea", place(2, 1))]).unwrap();
    assert_eq!(
        ReadPosition::restored(read.epoch(), read.runs()),
        Ok(read.clone())
    );
    let text = serde_json::to_string(&read).unwrap();
    assert_eq!(serde_json::from_str::<ReadPosition>(&text).unwrap(), read);
}
