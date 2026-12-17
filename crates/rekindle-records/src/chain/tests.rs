//! The chain over an in-memory [`RecordPort`]: records are maps of subkeys,
//! writes need the record's owner keypair.

use rekindle_codec::capnp_codec::chain::{
    encode_chain_head, encode_chain_page, ChainHead, ChainPage,
};
use rekindle_types::dht_layout::dm_participant;

use super::{
    append, head, local_pages_after, own_newest_page, read_after, read_own_log_after,
    retire_through, ChainError, PagePointer,
};
use crate::port::{PortError, RecordPort};
use crate::schema;

use super::mem_port::{entries, participant, MemPort};

fn seqs(read: &super::ChainRead) -> Vec<u64> {
    read.entries.iter().map(|e| e.seq).collect()
}

#[tokio::test]
async fn appends_read_back_in_order() {
    let (port, key, owner) = participant().await;
    let first = append(&port, &key, &owner, &entries(1..=2)).await.unwrap();
    let second = append(&port, &key, &owner, &entries(3..=5)).await.unwrap();
    assert_eq!((first.first_seq, first.last_seq), (1, 2));
    assert_eq!((second.first_seq, second.last_seq), (3, 5));
    assert_eq!(head(&port, &key).await.unwrap(), Some(second));

    let read = read_after(&port, &key, 0).await.unwrap();
    assert_eq!(seqs(&read), vec![1, 2, 3, 4, 5]);
    assert_eq!(read.entries[4].ciphertext, vec![5; 3]);
    assert_eq!((read.last_seq, read.retired_gap), (5, None));
}

#[tokio::test]
async fn reads_only_after_the_cursor() {
    let (port, key, owner) = participant().await;
    for batch in [1..=2, 3..=4, 5..=6] {
        append(&port, &key, &owner, &entries(batch)).await.unwrap();
    }
    assert_eq!(
        seqs(&read_after(&port, &key, 3).await.unwrap()),
        vec![4, 5, 6]
    );
    assert_eq!(read_after(&port, &key, 6).await.unwrap().entries.len(), 0);
    let empty = participant().await;
    assert_eq!(
        read_after(&empty.0, &empty.1, 0).await.unwrap(),
        super::ChainRead::default()
    );
}

#[tokio::test]
async fn a_known_chain_seq_bounds_gap_reads() {
    let (port, key, owner) = participant().await;
    let old = append(&port, &key, &owner, &entries(1..=2)).await.unwrap();
    let new = append(&port, &key, &owner, &entries(3..=4)).await.unwrap();
    let head = dm_participant::HEAD;
    port.overwrite(&key, head, encode_chain_head(&unretired(old)).unwrap());
    port.write_transactional(&key, head, encode_chain_head(&unretired(new)).unwrap());

    let read = super::read_log_reaching(&port, &key, head, 0, 2)
        .await
        .unwrap();
    assert_eq!((read.last_seq, port.newest_reads()), (2, 0));
    let read = super::read_log_reaching(&port, &key, head, 2, 4)
        .await
        .unwrap();
    assert_eq!(
        (seqs(&read), read.last_seq, port.newest_reads()),
        (vec![3, 4], 4, 1)
    );
    let read = super::read_log_reaching(&port, &key, head, 1, 5)
        .await
        .unwrap();
    assert_eq!(
        (seqs(&read), read.last_seq, port.newest_reads()),
        (vec![2], 2, 1 + super::GAP_READS)
    );
}

#[tokio::test]
async fn retire_stops_the_walk_and_reports_the_gap() {
    let (port, key, owner) = participant().await;
    let first = append(&port, &key, &owner, &entries(1..=2)).await.unwrap();
    for batch in [3..=4, 5..=6] {
        append(&port, &key, &owner, &entries(batch)).await.unwrap();
    }
    retire_through(&port, &key, &owner, 4).await.unwrap();
    // The retired pages are never fetched: break the first one.
    port.overwrite(&first.page_key, 0, vec![0xff; 9]);
    let read = read_after(&port, &key, 0).await.unwrap();
    assert_eq!(seqs(&read), vec![5, 6]);
    assert_eq!(read.retired_gap, Some(4));
    let caught_up = read_after(&port, &key, 5).await.unwrap();
    assert_eq!((seqs(&caught_up), caught_up.retired_gap), (vec![6], None));

    // The mark only moves up, and never past the chain's end.
    retire_through(&port, &key, &owner, 2).await.unwrap();
    assert_eq!(super::retired_through(&port, &key).await.unwrap(), 4);
    assert_eq!(
        retire_through(&port, &key, &owner, 7).await,
        Err(ChainError::RetireBeyondHead {
            seq: 7,
            last_seq: 6
        })
    );
}

/// A head naming `newest` with nothing retired.
fn unretired(newest: PagePointer) -> ChainHead {
    ChainHead {
        newest,
        retired_through: 0,
    }
}

/// Finding R5-5: the mark rides in `HEAD`, so an append after a retire
/// keeps it, and a head whose mark is past its newest page is refused.
#[tokio::test]
async fn an_append_after_a_retire_keeps_the_mark() {
    let (port, key, owner) = participant().await;
    for batch in [1..=2, 3..=4] {
        append(&port, &key, &owner, &entries(batch)).await.unwrap();
    }
    retire_through(&port, &key, &owner, 2).await.unwrap();
    append(&port, &key, &owner, &entries(5..=5)).await.unwrap();
    let read = read_after(&port, &key, 0).await.unwrap();
    assert_eq!((seqs(&read), read.retired_gap), (vec![3, 4, 5], Some(2)));

    let newest = head(&port, &key).await.unwrap().unwrap();
    let past = ChainHead {
        retired_through: newest.last_seq + 1,
        newest,
    };
    port.overwrite(
        &key,
        dm_participant::HEAD,
        rekindle_codec::capnp_codec::chain::encode_chain_head(&past).unwrap(),
    );
    assert!(matches!(
        read_after(&port, &key, 0).await,
        Err(ChainError::Malformed { .. })
    ));
}

#[tokio::test]
async fn pages_are_sealed_one_per_append() {
    let (port, key, owner) = participant().await;
    for i in 0..40u8 {
        append(&port, &key, &owner, &[vec![i]]).await.unwrap();
    }
    assert_eq!(port.records(), 41);
    let read = read_after(&port, &key, 0).await.unwrap();
    assert_eq!(seqs(&read), (1..=40).collect::<Vec<_>>());
    // A page's owner keypair is gone: another writer cannot rewrite it.
    let page = head(&port, &key).await.unwrap().unwrap();
    let rewrite = port
        .write_once(&page.page_key, 0, vec![0], Some(&owner))
        .await;
    assert!(matches!(rewrite, Err(PortError::NotWritable(_))));
    // An empty or oversized append writes nothing.
    assert_eq!(
        append(&port, &key, &owner, &[]).await,
        Err(ChainError::EmptyAppend)
    );
    let big = append(&port, &key, &owner, &[vec![7; 40_000]]).await;
    assert!(matches!(big, Err(ChainError::TooLarge { .. })));
    assert_eq!(port.records(), 41);
}

#[tokio::test]
async fn malformed_pages_are_refused() {
    let (port, key, owner) = participant().await;
    append(&port, &key, &owner, &entries(1..=2)).await.unwrap();
    let newest = append(&port, &key, &owner, &entries(3..=4)).await.unwrap();

    let refuse = |page: Vec<u8>| {
        port.overwrite(&newest.page_key, 0, page);
        read_after(&port, &key, 0)
    };
    assert!(matches!(
        refuse(vec![0xff; 9]).await,
        Err(ChainError::Malformed { .. })
    ));
    // One entry short of its pointer.
    let short = ChainPage {
        prev: None,
        first_seq: 3,
        entries: entries(3..=3),
    };
    assert!(matches!(
        refuse(encode_chain_page(&short).unwrap()).await,
        Err(ChainError::Malformed { .. })
    ));
    // A link that does not end right before the page.
    let gap = ChainPage {
        prev: Some(PagePointer {
            page_key: "VLD0:x".into(),
            first_seq: 1,
            last_seq: 1,
        }),
        first_seq: 3,
        entries: entries(3..=4),
    };
    assert!(matches!(
        refuse(encode_chain_page(&gap).unwrap()).await,
        Err(ChainError::Malformed { .. })
    ));
    // A HEAD with an empty range.
    port.overwrite(&key, dm_participant::HEAD, vec![0; 4]);
    assert!(matches!(
        read_after(&port, &key, 0).await,
        Err(ChainError::Malformed { .. })
    ));
}

#[test]
fn page_runs_fill_each_page_in_order() {
    let small: Vec<Vec<u8>> = (1..=20u8).map(|i| vec![i; 300]).collect();
    let runs = super::page_runs(&small).unwrap();
    assert_eq!(runs.len(), 1, "twenty small entries share one page");
    assert_eq!(runs[0], &small[..]);

    let large: Vec<Vec<u8>> = (1..=5u8)
        .map(|i| vec![i; super::page::PAGE_CAP / 3])
        .collect();
    let runs = super::page_runs(&large).unwrap();
    assert!(runs.len() > 1, "large entries span pages");
    assert_eq!(runs.concat(), large, "in order, each entry once");
    for run in &runs {
        assert_ne!(run.len(), 0);
    }

    assert!(matches!(
        super::page_runs(&[vec![0xa5; super::page::PAGE_CAP]]),
        Err(ChainError::TooLarge { .. })
    ));
}

/// A member's op log: the chain's head is `M`/`GOV_HEAD`, nothing else in
/// the record moves, and the log is read without a retire mark.
#[tokio::test]
async fn an_op_log_chains_on_the_member_records_gov_head() {
    use rekindle_types::dht_layout::member_record;
    let port = MemPort::default();
    let (lease, key, owner) = port.create(&schema::member_record(), None).await.unwrap();
    port.release(lease).await;
    let gov_head = member_record::GOV_HEAD;
    super::append_at(&port, &key, gov_head, &owner, &entries(1..=2))
        .await
        .unwrap();
    let newest = super::append_at(&port, &key, gov_head, &owner, &entries(3..=3))
        .await
        .unwrap();
    assert_eq!(
        super::head_at(&port, &key, gov_head).await.unwrap(),
        Some(newest)
    );
    assert_eq!(head(&port, &key).await.unwrap(), None);
    let read = super::read_log_after(&port, &key, gov_head, 1)
        .await
        .unwrap();
    assert_eq!(seqs(&read), vec![2, 3]);
    assert_eq!((read.last_seq, read.retired_gap), (3, None));
}

/// E2.5i: an append reads its own `HEAD` from the local copy. A chain's
/// first append has no `HEAD` anywhere, and a read that asks the network
/// for it waits out the fanout (`get_value_timeout_ms`, then the pool's
/// readiness wait); here it never answers, so an append that asks hangs.
#[tokio::test]
async fn an_append_never_asks_the_network_for_its_own_head() {
    let (port, key, owner) = participant().await;
    port.stall_network(true);
    let first = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        append(&port, &key, &owner, &entries(1..=1)),
    )
    .await
    .expect("the first append does not wait on the network")
    .unwrap();
    let second = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        append(&port, &key, &owner, &entries(2..=3)),
    )
    .await
    .expect("a later append reads its HEAD locally")
    .unwrap();
    assert_eq!(
        (first.first_seq, second.first_seq, second.last_seq),
        (1, 2, 3)
    );
}

/// E2.5i: a `HEAD` newer than our copy (another device's append) wins the
/// write; the append chains onto it in the next round instead of failing.
/// Only the write reveals it: reads that go to the network never answer.
#[tokio::test]
async fn an_append_superseded_by_a_newer_head_chains_onto_it() {
    let (port, key, owner) = participant().await;
    let ours = append(&port, &key, &owner, &entries(1..=2)).await.unwrap();
    // Another writer appended 3..=4 after our copy was taken.
    let theirs = append(&port, &key, &owner, &entries(3..=4)).await.unwrap();
    port.overwrite(
        &key,
        dm_participant::HEAD,
        super::page::encode_head(&unretired(ours)).unwrap(),
    );
    port.write_remote(
        &key,
        dm_participant::HEAD,
        super::page::encode_head(&unretired(theirs)).unwrap(),
    );

    port.stall_network(true);
    let appended = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        append(&port, &key, &owner, &entries(5..=5)),
    )
    .await
    .expect("the append does not wait on the network")
    .unwrap();
    port.stall_network(false);
    assert_eq!((appended.first_seq, appended.last_seq), (5, 5));
    assert_eq!(head(&port, &key).await.unwrap(), Some(appended));
    let read = read_after(&port, &key, 0).await.unwrap();
    assert_eq!(seqs(&read), vec![1, 2, 3, 4, 5]);
}

/// S7 record warming: a writer re-learns its own pages above a floor from
/// its local copies, newest first, without asking the network.
#[tokio::test]
async fn a_writer_lists_its_own_pages_above_a_floor_locally() {
    let (port, key, owner) = participant().await;
    let mut written = Vec::new();
    for run in [1..=2, 3..=5, 6..=6] {
        written.push(append(&port, &key, &owner, &entries(run)).await.unwrap());
    }
    port.stall_network(true);
    let reads = port.network_reads();
    let above = |floor| local_pages_after(&port, &key, dm_participant::HEAD, floor);
    let all = tokio::time::timeout(std::time::Duration::from_secs(5), above(0))
        .await
        .expect("the walk never waits on the network")
        .unwrap();
    assert_eq!(all, written.iter().rev().cloned().collect::<Vec<_>>());
    assert_eq!(
        above(4).await.unwrap(),
        vec![written[2].clone(), written[1].clone()]
    );
    assert_eq!(above(6).await.unwrap(), Vec::<PagePointer>::new());
    assert_eq!(port.network_reads(), reads);
}

/// Two appends of ours at one seq (plan E3.3, CHN1): the later one read
/// our head before the earlier one's head landed, and is refused with
/// `SeqMoved` at its head write; the head the earlier one wrote stays.
#[tokio::test]
async fn an_append_whose_own_head_moved_is_refused() {
    let (port, key, owner) = participant().await;
    let first = super::append_exact(
        &port,
        &key,
        dm_participant::HEAD,
        &owner,
        1,
        &entries(1..=1),
    )
    .await
    .unwrap();
    let won = ChainHead {
        newest: PagePointer {
            page_key: "VLD0:the-other-append".into(),
            first_seq: 2,
            last_seq: 2,
        },
        retired_through: 0,
    };
    let won_bytes = super::page::encode_head(&won).unwrap();
    port.land_on_next_create(&key, dm_participant::HEAD, won_bytes);
    let refused = super::append_exact(
        &port,
        &key,
        dm_participant::HEAD,
        &owner,
        2,
        &entries(9..=9),
    )
    .await;
    assert_eq!(
        refused,
        Err(ChainError::SeqMoved {
            expected: 2,
            next: 3
        }),
        "an append whose own head moved is refused"
    );
    let kept = head(&port, &key).await.unwrap().unwrap();
    assert_eq!(kept, won.newest, "the head the other append wrote stays");
    assert_ne!(kept, first);
}

/// 163: a writer's newest page comes from its own copy of `HEAD`, never a
/// network read of it: a member's first post found no value to reach
/// consensus on and waited out the fanout before it appended anything.
#[tokio::test]
async fn a_writers_newest_page_is_read_from_its_own_head() {
    let (port, key, owner) = participant().await;
    port.stall_network(true);
    let empty = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        own_newest_page(&port, &key, dm_participant::HEAD),
    )
    .await
    .expect("an unwritten chain is not asked of the network")
    .unwrap();
    assert_eq!(empty, Vec::new());
    append(&port, &key, &owner, &entries(1..=1)).await.unwrap();
    append(&port, &key, &owner, &entries(2..=3)).await.unwrap();
    let reads = port.network_reads();
    let page = own_newest_page(&port, &key, dm_participant::HEAD)
        .await
        .unwrap();
    assert_eq!(
        page.iter()
            .map(|e| (e.seq, e.ciphertext.clone()))
            .collect::<Vec<_>>(),
        vec![
            (2, entries(2..=2)[0].clone()),
            (3, entries(3..=3)[0].clone())
        ]
    );
    assert_eq!(port.network_reads(), reads);
}

/// 163: a log only this device writes is read after a cursor from our own
/// copy of its head and pages, never asked of the network: an unwritten log
/// reads as empty at once, a written one returns every entry above the
/// cursor.
#[tokio::test]
async fn a_sole_writers_log_is_read_from_its_own_copy() {
    let (port, key, owner) = participant().await;
    port.stall_network(true);
    let empty = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        read_own_log_after(&port, &key, dm_participant::HEAD, 0),
    )
    .await
    .expect("an unwritten log is not asked of the network")
    .unwrap();
    assert_eq!((seqs(&empty), empty.last_seq), (Vec::new(), 0));
    append(&port, &key, &owner, &entries(1..=2)).await.unwrap();
    append(&port, &key, &owner, &entries(3..=4)).await.unwrap();
    let reads = port.network_reads();
    let read = read_own_log_after(&port, &key, dm_participant::HEAD, 1)
        .await
        .unwrap();
    assert_eq!((seqs(&read), read.last_seq), (vec![2, 3, 4], 4));
    assert_eq!(read.entries[2].ciphertext, entries(4..=4)[0]);
    assert_eq!(port.network_reads(), reads);
}

/// 163: our copy of `HEAD` is stale (another device of ours appended, or a
/// fresh local store): an append sealed at the stale tip is refused with
/// `SeqMoved` once the newer head wins its write, and that write stores the
/// newer head as our copy, so the next newest-page read chains onto it.
#[tokio::test]
async fn a_stale_own_head_is_refused_then_read_anew() {
    let (port, key, owner) = participant().await;
    let ours = append(&port, &key, &owner, &entries(1..=2)).await.unwrap();
    let theirs = append(&port, &key, &owner, &entries(3..=4)).await.unwrap();
    port.overwrite(
        &key,
        dm_participant::HEAD,
        super::page::encode_head(&unretired(ours)).unwrap(),
    );
    port.write_remote(
        &key,
        dm_participant::HEAD,
        super::page::encode_head(&unretired(theirs)).unwrap(),
    );
    let stale = own_newest_page(&port, &key, dm_participant::HEAD)
        .await
        .unwrap();
    assert_eq!(stale.last().map(|e| e.seq), Some(2), "our copy is stale");
    let refused = super::append_exact(
        &port,
        &key,
        dm_participant::HEAD,
        &owner,
        3,
        &entries(9..=9),
    )
    .await;
    assert_eq!(
        refused,
        Err(ChainError::SeqMoved {
            expected: 3,
            next: 5
        }),
        "the append sealed at the stale tip is refused"
    );
    let fresh = own_newest_page(&port, &key, dm_participant::HEAD)
        .await
        .unwrap();
    assert_eq!(
        fresh.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![3, 4],
        "the next read chains onto the head that won"
    );
}

#[tokio::test]
async fn a_traced_gap_read_reports_its_reads_and_head_seq() {
    let (port, key, owner) = participant().await;
    let old = append(&port, &key, &owner, &entries(1..=2)).await.unwrap();
    let new = append(&port, &key, &owner, &entries(3..=4)).await.unwrap();
    let head = dm_participant::HEAD;
    port.overwrite(&key, head, encode_chain_head(&unretired(old)).unwrap());
    port.write_transactional(&key, head, encode_chain_head(&unretired(new)).unwrap());

    let direct = super::read_log_reaching_traced(&port, &key, head, 0, 2)
        .await
        .unwrap();
    assert_eq!((direct.reads, direct.head_seq), (1, None));
    let gap = super::read_log_reaching_traced(&port, &key, head, 2, 4)
        .await
        .unwrap();
    assert_eq!((gap.read.last_seq, gap.reads), (4, 2));
    assert!(gap.head_seq.is_some());
    let short = super::read_log_reaching_traced(&port, &key, head, 1, 5)
        .await
        .unwrap();
    assert_eq!(
        (short.read.last_seq, short.reads, short.head_seq),
        (2, 1 + super::GAP_READS, None)
    );
}
