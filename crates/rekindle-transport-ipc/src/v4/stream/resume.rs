//! Suspended transfers: what a receiver keeps of a transfer that was
//! interrupted, so its sender continues it instead of sending it again.
//!
//! A transfer its sender stops (STREAM_CANCEL), or whose session ends
//! under it, is suspended: the record here keeps how far its delivery got
//! (the chunks delivered in order, their bytes, and the digest state over
//! them) and what its STREAM_OPEN announced. A transfer that failed on its
//! own content, that its receiver abandoned, or that its sender ended for
//! good (STREAM_RESET) is not kept.
//!
//! The position is the receiver's to state and never the sender's: a
//! STREAM_RESUME names the transfer and restates its announcement, and the
//! answer ([`Held`], STREAM_HELD) says where it continues. A sender cannot
//! be out of step with a position it is told.
//!
//! The record outlives the session that made an entry, which is the
//! interruption a resume matters most for. It is keyed by the peer the
//! session authenticated and the transfer's id, so a peer continues only
//! its own transfers; an entry is kept for a bounded time and the record
//! holds a bounded number of them.
//!
//! The digest state travels with the position (`reassembler::Progress`):
//! a resumed transfer's content is proved whole at its end against the
//! digest its OPEN announced, and nothing received before the interruption
//! is read again. That is what makes a transfer carried by more than one
//! session one transfer; each session's frames are proved by that
//! session's own audit chain (`audit::chain`), which is anchored on its
//! own handshake and continues nothing of an earlier session's.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::v4::clock::Instant;
use crate::v4::stream::inbound::{Announced, Closed};
use crate::v4::stream::reassembler::Progress;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::failure::FailureCode;

/// How long, and how many, suspended transfers are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResumeConfig {
    /// How long a suspended transfer is kept for its sender to continue.
    /// Its sender is told (`Held::kept_for_ms`); after it a resume is
    /// refused (`ResumeWindowExpired`) and the transfer is sent anew.
    pub kept_for: Duration,
    /// The most transfers kept at once. A transfer interrupted with as
    /// many kept, none of them past its time, is not kept: it ends as
    /// failed.
    pub most: usize,
}

impl Default for ResumeConfig {
    /// Five minutes, and one for each stream number.
    fn default() -> Self {
        Self { kept_for: Duration::from_secs(300), most: crate::v4::config::STREAM_NUMBERS }
    }
}

/// What a receiver holds of a transfer: the chunks delivered in order from
/// its first, the bytes they are, and for how long the transfer is kept
/// from an interruption. The sender continues from chunk `chunks`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub chunks: u32,
    pub bytes: u64,
    /// Zero when nothing is kept: the transfer cannot be continued.
    pub kept_for_ms: u32,
}

impl Held {
    /// Nothing held and nothing kept.
    pub const NOTHING: Self = Self { chunks: 0, bytes: 0, kept_for_ms: 0 };

    fn of(progress: &Progress, kept_for: Duration) -> Self {
        Self {
            // A transfer has at most a u32 of chunks (`inbound::chunk_count`).
            chunks: u32::try_from(progress.next_chunk).expect("a transfer's chunks are counted by a u32"),
            bytes: progress.bytes,
            kept_for_ms: u32::try_from(kept_for.as_millis()).unwrap_or(u32::MAX),
        }
    }
}

/// Why a transfer is not continued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotResumed {
    /// Nothing is kept of a transfer of that id from this peer: it was
    /// never suspended here, or it was forgotten.
    Unknown,
    /// It was kept, and for longer ago than transfers are kept.
    Expired,
    /// The resume restates another announcement than the transfer's OPEN
    /// made: it is not the same content.
    AnotherStatement,
    /// The session resuming it agreed a lower clearance than the session
    /// it was opened in: what that session was cleared to carry, this one
    /// is not shown to be.
    BelowClearance,
}

impl NotResumed {
    /// The code a STREAM_RESUME_DENY carries for it.
    #[must_use]
    pub fn failure_code(self) -> FailureCode {
        match self {
            Self::Unknown => FailureCode::TransferIdUnknown,
            Self::Expired => FailureCode::ResumeWindowExpired,
            Self::AnotherStatement => FailureCode::ContentAnchorMismatch,
            Self::BelowClearance => FailureCode::ClearanceInsufficient,
        }
    }
}

/// A suspended transfer taken to be continued.
#[derive(Debug)]
pub struct Resumed {
    /// Where its delivery got to.
    pub from: Progress,
    /// What its OPEN announced, which it is held to still.
    pub announced: Announced,
    /// The session that suspended it.
    pub suspended_in: uuid::Uuid,
}

/// A suspended transfer forgotten or past its time: the session that
/// suspended it and the stream it was on there, for that session's
/// application to be told its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    pub session: uuid::Uuid,
    pub stream_id: u8,
    pub transfer_id: uuid::Uuid,
}

/// The session a transfer is interrupted or continued in: the peer it
/// authenticated, its id, and the clearance it agreed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub peer: [u8; 32],
    pub id: uuid::Uuid,
    pub clearance: Clearance,
}

struct Entry {
    progress: Progress,
    announced: Announced,
    session: uuid::Uuid,
    /// The clearance of the session the transfer was open in.
    clearance: Clearance,
    stream_id: u8,
    until: Instant,
}

impl Entry {
    fn held(&self, kept_for: Duration) -> Held {
        Held::of(&self.progress, kept_for)
    }
}

struct Kept {
    config: ResumeConfig,
    /// By the peer's id and the transfer's.
    entries: HashMap<([u8; 32], uuid::Uuid), Entry>,
}

/// The suspended transfers of every session that shares this handle: a
/// server's sessions, or the sessions a dialler makes with one
/// configuration. Cloning it shares the record.
#[derive(Clone)]
pub struct Suspended(Arc<parking_lot::Mutex<Kept>>);

impl Default for Suspended {
    fn default() -> Self {
        Self::new(ResumeConfig::default())
    }
}

impl std::fmt::Debug for Suspended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kept = self.0.lock();
        f.debug_struct("Suspended").field("config", &kept.config).field("kept", &kept.entries.len()).finish()
    }
}

impl Suspended {
    /// An empty record keeping under `config`.
    #[must_use]
    pub fn new(config: ResumeConfig) -> Self {
        Self(Arc::new(parking_lot::Mutex::new(Kept { config, entries: HashMap::new() })))
    }

    /// How many transfers are kept, those past their time included until
    /// something next looks.
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.lock().entries.len()
    }

    /// Keep `closed`, the transfer the peer of `session` was sending on
    /// its `stream_id`, interrupted at `now`. What is held of it, with how
    /// long it is kept; `None` when the record is full of transfers still
    /// within their time, and the transfer is not kept.
    pub fn suspend(&self, session: Session, stream_id: u8, closed: Closed, now: Instant) -> Option<Held> {
        let mut kept = self.0.lock();
        let config = kept.config;
        let key = (session.peer, closed.transfer_id);
        if kept.entries.len() >= config.most && !kept.entries.contains_key(&key) {
            // Room is made only of what nobody can continue any more.
            kept.entries.retain(|_, entry| now < entry.until);
            if kept.entries.len() >= config.most {
                return None;
            }
        }
        let entry = Entry {
            progress: closed.progress,
            announced: closed.announced,
            session: session.id,
            clearance: session.clearance,
            stream_id,
            until: now + config.kept_for,
        };
        let held = entry.held(config.kept_for);
        kept.entries.insert(key, entry);
        Some(held)
    }

    /// What is held at `now` of `peer`'s suspended transfer `transfer_id`;
    /// `None` when nothing is kept of it, or what was is past its time.
    #[must_use]
    pub fn stated(&self, peer: [u8; 32], transfer_id: uuid::Uuid, now: Instant) -> Option<Held> {
        let kept = self.0.lock();
        let entry = kept.entries.get(&(peer, transfer_id)).filter(|entry| now < entry.until)?;
        Some(entry.held(kept.config.kept_for))
    }

    /// What is held at `now` of the suspended transfer `transfer_id` of
    /// `session`'s peer, for a resume in `session` restating `announced`;
    /// and the session that suspended it. The transfer stays kept.
    ///
    /// # Errors
    ///
    /// [`NotResumed`]; one past its time is forgotten here.
    pub fn held(&self, session: Session, transfer_id: uuid::Uuid, announced: Announced, now: Instant) -> Result<(Held, uuid::Uuid), NotResumed> {
        let mut kept = self.0.lock();
        let kept_for = kept.config.kept_for;
        let std::collections::hash_map::Entry::Occupied(entry) = kept.entries.entry((session.peer, transfer_id)) else {
            return Err(NotResumed::Unknown);
        };
        if now >= entry.get().until {
            entry.remove();
            return Err(NotResumed::Expired);
        }
        if entry.get().announced != announced {
            return Err(NotResumed::AnotherStatement);
        }
        if session.clearance < entry.get().clearance {
            return Err(NotResumed::BelowClearance);
        }
        Ok((entry.get().held(kept_for), entry.get().session))
    }

    /// Take `peer`'s suspended transfer `transfer_id` to continue it: it
    /// is kept no longer. `None` when nothing is kept of it.
    pub fn resume(&self, peer: [u8; 32], transfer_id: uuid::Uuid) -> Option<Resumed> {
        let entry = self.0.lock().entries.remove(&(peer, transfer_id))?;
        Some(Resumed { from: entry.progress, announced: entry.announced, suspended_in: entry.session })
    }

    /// Forget `peer`'s suspended transfer `transfer_id`: it cannot be
    /// continued. What it was, when one was kept.
    pub fn forget(&self, peer: [u8; 32], transfer_id: uuid::Uuid) -> Option<Ended> {
        let entry = self.0.lock().entries.remove(&(peer, transfer_id))?;
        Some(Ended { session: entry.session, stream_id: entry.stream_id, transfer_id })
    }

    /// Forget every transfer this end of `session` suspended that is past
    /// its time at `now`: each, for the session's application to be told
    /// its end.
    ///
    /// An end of a session is its id and the peer it authenticated: both
    /// ends of one session have its id, and where one record is shared by
    /// both (two ends in one process), each ends only what its own peer
    /// was sending it.
    pub fn expired_of(&self, session: Session, now: Instant) -> Vec<Ended> {
        let mut ended = Vec::new();
        self.0.lock().entries.retain(|(peer, transfer_id), entry| {
            let expired = *peer == session.peer && entry.session == session.id && now >= entry.until;
            if expired {
                ended.push(Ended { session: session.id, stream_id: entry.stream_id, transfer_id: *transfer_id });
            }
            !expired
        });
        ended
    }

    /// When the first of the transfers this end of `session` suspended
    /// passes its time; `None` when it has none kept.
    #[must_use]
    pub fn next_expiry_of(&self, session: Session) -> Option<Instant> {
        let kept = self.0.lock();
        let own = kept.entries.iter().filter(|((peer, _), entry)| *peer == session.peer && entry.session == session.id);
        own.map(|(_, entry)| entry.until).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::bulk::pool::PlaintextBuf;
    use crate::v4::stream::reassembler::Reassembler;

    const PEER: [u8; 32] = [1; 32];
    const OTHER_PEER: [u8; 32] = [2; 32];
    const SESSION: uuid::Uuid = uuid::Uuid::from_u128(100);
    const LATER_SESSION: uuid::Uuid = uuid::Uuid::from_u128(101);
    const TRANSFER: uuid::Uuid = uuid::Uuid::from_u128(7);
    const KEPT_FOR: Duration = Duration::from_secs(10);
    const HERE: Session = Session { peer: PEER, id: SESSION, clearance: Clearance::Internal };
    const LATER: Session = Session { peer: PEER, id: LATER_SESSION, clearance: Clearance::Internal };

    fn at(seconds: u64) -> Instant {
        Instant::from_nanos(seconds * 1_000_000_000)
    }

    fn announced() -> Announced {
        Announced::new(40, 4, [9; 32]).expect("ten chunks")
    }

    /// The transfer `transfer_id` interrupted with `chunks` of its chunks
    /// delivered.
    fn interrupted(transfer_id: uuid::Uuid, chunks: u32) -> Closed {
        let mut reassembler = Reassembler::new(8, Progress::start());
        for index in 0..chunks {
            let data = vec![u8::try_from(index).unwrap(); 4];
            let digest = *blake3::hash(&data).as_bytes();
            reassembler.insert_with_digest(index, PlaintextBuf::Owned(data.into()), digest, |_, _| {}).expect("in order");
        }
        Closed { transfer_id, progress: reassembler.progress(), announced: announced() }
    }

    fn keeping(most: usize) -> Suspended {
        Suspended::new(ResumeConfig { kept_for: KEPT_FOR, most })
    }

    #[test]
    fn what_is_held_of_a_suspended_transfer_is_what_was_delivered_of_it() {
        let suspended = keeping(4);
        let held = suspended.suspend(HERE,3, interrupted(TRANSFER, 3), at(0));
        assert_eq!(held, Some(Held { chunks: 3, bytes: 12, kept_for_ms: 10_000 }));
        assert_eq!(suspended.held(HERE,TRANSFER, announced(), at(9)), Ok((held.unwrap(), SESSION)), "asking leaves it kept");

        let resumed = suspended.resume(PEER, TRANSFER).expect("kept");
        assert_eq!((resumed.from.next_chunk, resumed.from.bytes, resumed.announced), (3, 12, announced()));
        assert_eq!(resumed.suspended_in, SESSION);
        assert_eq!(resumed.from.content_hash(), interrupted(TRANSFER, 3).progress.content_hash(), "the digest state continues");
        assert_eq!(suspended.count(), 0, "a transfer continued is kept no longer");
        assert!(suspended.resume(PEER, TRANSFER).is_none());
    }

    #[test]
    fn a_transfer_is_continued_only_by_the_peer_that_was_sending_it() {
        let suspended = keeping(4);
        suspended.suspend(HERE,3, interrupted(TRANSFER, 3), at(0));
        let other = Session { peer: OTHER_PEER, ..HERE };
        assert_eq!(suspended.held(other, TRANSFER, announced(), at(1)), Err(NotResumed::Unknown));
        assert_eq!(suspended.stated(OTHER_PEER, TRANSFER, at(1)), None);
        assert!(suspended.resume(OTHER_PEER, TRANSFER).is_none());
        assert!(suspended.forget(OTHER_PEER, TRANSFER).is_none());
        assert_eq!(suspended.count(), 1);
    }

    #[test]
    fn a_resume_is_refused_with_its_reason_and_a_refusal_changes_nothing_still_kept() {
        let suspended = keeping(4);
        suspended.suspend(HERE,3, interrupted(TRANSFER, 3), at(0));

        assert_eq!(suspended.held(HERE,uuid::Uuid::from_u128(8), announced(), at(1)), Err(NotResumed::Unknown));
        let another = Announced::new(40, 4, [0; 32]).unwrap();
        assert_eq!(suspended.held(HERE,TRANSFER, another, at(1)), Err(NotResumed::AnotherStatement));
        assert!(suspended.held(HERE,TRANSFER, announced(), at(1)).is_ok(), "another statement costs the transfer nothing");

        // At its time exactly it is past it, and asking forgets it.
        assert_eq!(suspended.held(HERE,TRANSFER, announced(), at(10)), Err(NotResumed::Expired));
        assert_eq!(suspended.held(HERE,TRANSFER, announced(), at(10)), Err(NotResumed::Unknown));

        assert_eq!(
            [NotResumed::Unknown, NotResumed::Expired, NotResumed::AnotherStatement, NotResumed::BelowClearance]
                .map(NotResumed::failure_code),
            [
                FailureCode::TransferIdUnknown,
                FailureCode::ResumeWindowExpired,
                FailureCode::ContentAnchorMismatch,
                FailureCode::ClearanceInsufficient
            ]
        );
    }

    #[test]
    fn a_transfer_is_continued_in_a_later_session_of_no_lower_clearance() {
        let suspended = keeping(4);
        suspended.suspend(HERE, 3, interrupted(TRANSFER, 3), at(0));
        let lower = Session { clearance: Clearance::Public, ..LATER };
        assert_eq!(suspended.held(lower, TRANSFER, announced(), at(1)), Err(NotResumed::BelowClearance));
        let higher = Session { clearance: Clearance::Secret, ..LATER };
        assert_eq!(suspended.held(higher, TRANSFER, announced(), at(1)).map(|(held, session)| (held.chunks, session)), Ok((3, SESSION)));
        assert_eq!(suspended.stated(PEER, TRANSFER, at(1)).map(|held| held.chunks), Some(3));
        assert_eq!(suspended.stated(PEER, TRANSFER, at(10)), None, "past its time nothing is stated of it");
    }

    #[test]
    fn a_full_record_makes_room_only_of_what_is_past_its_time() {
        let suspended = keeping(2);
        let [first, second, third] = [1, 2, 3].map(uuid::Uuid::from_u128);
        assert!(suspended.suspend(HERE,1, interrupted(first, 1), at(0)).is_some());
        assert!(suspended.suspend(HERE,2, interrupted(second, 1), at(5)).is_some());
        assert_eq!(suspended.suspend(HERE,3, interrupted(third, 1), at(6)), None, "both are within their time");
        assert_eq!(suspended.count(), 2);

        // Suspended again, a transfer already kept takes no second place.
        assert!(suspended.suspend(HERE,2, interrupted(second, 2), at(6)).is_some());

        // The first is past its time at 10; the second, kept anew at 6, is not.
        assert!(suspended.suspend(HERE,3, interrupted(third, 1), at(10)).is_some());
        assert_eq!(suspended.held(HERE,first, announced(), at(10)), Err(NotResumed::Unknown));
        assert!(suspended.held(HERE,second, announced(), at(10)).is_ok());
    }

    #[test]
    fn a_sessions_own_suspended_transfers_end_at_their_time_or_when_forgotten() {
        let suspended = keeping(4);
        let [early, late, elsewhere] = [1, 2, 3].map(uuid::Uuid::from_u128);
        suspended.suspend(HERE,1, interrupted(early, 1), at(0));
        suspended.suspend(HERE,2, interrupted(late, 1), at(4));
        suspended.suspend(LATER,1, interrupted(elsewhere, 1), at(0));

        assert_eq!(suspended.next_expiry_of(HERE), Some(at(10)));
        assert_eq!(suspended.expired_of(HERE, at(9)), Vec::new());
        assert_eq!(suspended.expired_of(HERE, at(10)), [Ended { session: SESSION, stream_id: 1, transfer_id: early }]);
        assert_eq!(suspended.next_expiry_of(HERE), Some(at(14)));
        assert_eq!(suspended.count(), 2, "another session's is its own to end");

        assert_eq!(suspended.forget(PEER, late), Some(Ended { session: SESSION, stream_id: 2, transfer_id: late }));
        assert_eq!(suspended.next_expiry_of(HERE), None);
        assert_eq!(suspended.next_expiry_of(LATER), Some(at(10)));
    }

    /// Both ends of a session have its id. With one record shared by both
    /// (two ends in one process), each end ends only what its own peer was
    /// sending it.
    #[test]
    fn the_two_ends_of_a_session_each_end_only_their_own_suspended_transfers() {
        let suspended = keeping(4);
        let other_end = Session { peer: OTHER_PEER, ..HERE };
        suspended.suspend(HERE, 1, interrupted(TRANSFER, 1), at(0));

        assert_eq!(suspended.next_expiry_of(other_end), None);
        assert!(suspended.expired_of(other_end, at(10)).is_empty(), "the other end's lane does not take it");
        assert_eq!(suspended.expired_of(HERE, at(10)), [Ended { session: SESSION, stream_id: 1, transfer_id: TRANSFER }]);
    }
}
