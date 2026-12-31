use rekindle_workspace::arrangement::{Arrangement, ClientId};
use rekindle_workspace::session::{Op, Session, SessionName};
use rekindle_workspace::workspace::Change;

use super::*;

fn id() -> SessionId {
    SessionId::try_from("a".repeat(32)).unwrap()
}

/// The session after `revision` changes.
fn at(revision: u64) -> Workspace {
    let name = |n: u64| SessionName::try_from(format!("s{n}")).unwrap();
    let new = Workspace::new(Session::new(id(), name(0)), &Arrangement::default());
    (1..=revision).fold(new, |workspace, n| {
        let rename = Change::Session(Op::Rename(name(n)));
        workspace.apply(rename, ClientId(1)).unwrap().workspace
    })
}

fn live(revision: u64) -> Attachment {
    let opening = Attachment::new(Some(id())).next;
    let current = Event::Current(opening.attempt(), at(revision));
    opening.step(current).next
}

fn revision(attachment: &Attachment) -> (u64, bool) {
    let (workspace, current) = attachment.shown().expect("something is shown");
    (workspace.session().revision().0, current)
}

#[test]
fn a_change_missed_while_reading_is_read_after_it() {
    let read = |attachment: &Attachment| Effect::Read {
        attempt: attachment.attempt(),
        session: id(),
    };
    let asked = live(3).step(Event::Changed(id(), Revision(4)));
    assert_eq!(asked.effects, [read(&asked.next)]);
    let waiting = asked.next.step(Event::Changed(id(), Revision(6)));
    assert_eq!(waiting.effects, [], "an answer is on its way");
    let attempt = waiting.next.attempt();
    let behind = waiting.next.step(Event::Current(attempt, at(5)));
    assert_eq!(behind.effects, [read(&behind.next)]);
    let caught_up = behind.next.step(Event::Current(attempt, at(6)));
    assert_eq!(caught_up.effects, []);
}

#[test]
fn a_lost_link_keeps_what_was_shown_and_takes_what_the_host_kept() {
    let live = live(5);
    let old = live.attempt();
    let lost = live.step(Event::Lost(old)).next;
    assert_eq!(lost.changeable(), Err(Blocked::NotCurrent));
    let late = lost.step(Event::Current(old, at(9))).next;
    assert_eq!(revision(&late), (5, false), "an answer of the old link");
    let attempt = late.attempt();
    let back = late.step(Event::Current(attempt, at(4))).next;
    assert_eq!(revision(&back), (4, true), "the last copy the Host saved");
}

#[test]
fn a_reset_shows_nothing_until_the_host_answers() {
    let live = live(5);
    let attempt = live.attempt();
    let reset = live.step(Event::Reset(attempt));
    assert_eq!(reset.next.shown(), None);
    assert_eq!(reset.effects.first(), Some(&Effect::Clear));
}

#[test]
fn a_try_that_failed_is_said_while_the_next_is_waited_for() {
    let opening = Attachment::new(None).next;
    assert!(matches!(
        opening.state(),
        State::Opening { failed: None, .. }
    ));
    let attempt = opening.attempt();
    let failed = opening.step(Event::Failed(attempt, Stage::Connecting)).next;
    assert!(matches!(
        failed.state(),
        State::Opening {
            tries: 1,
            failed: Some(Stage::Connecting),
            ..
        }
    ));
}

/// Neither mismatch is tried again by itself, and both go on once whoever
/// is there has put them right and asks.
#[test]
fn a_mismatch_waits_for_the_person_and_goes_on_when_asked() {
    for (refused, ended) in [
        (Refused::OtherBuild, Ended::OtherBuild),
        (Refused::StaleDaemon, Ended::StaleDaemon),
    ] {
        let opening = Attachment::new(None).next;
        let attempt = opening.attempt();
        let over = opening.step(Event::Refused(attempt, refused));
        assert_eq!(over.next.state(), &State::Ended(ended));
        assert_eq!(over.effects, [Effect::Clear, Effect::Close]);
        let again = over.next.step(Event::Retry);
        assert!(matches!(again.next.state(), State::Opening { .. }));
        assert!(again
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::Open { .. })));
    }
}

#[test]
fn opening_gives_up_after_two_minutes_and_can_be_asked_again() {
    let mut attachment = Attachment::new(None).next;
    let attempt = attachment.attempt();
    let mut waited = Duration::ZERO;
    while matches!(attachment.state(), State::Opening { .. }) {
        let failed = attachment.step(Event::Failed(attempt, Stage::Connecting));
        for effect in &failed.effects {
            if let Effect::Open { after, .. } = effect {
                waited += *after;
            }
        }
        attachment = failed.next;
    }
    assert_eq!(waited, Duration::from_secs(119));
    let again = attachment.step(Event::Retry).next;
    assert!(matches!(again.state(), State::Opening { tries: 0, .. }));
}
