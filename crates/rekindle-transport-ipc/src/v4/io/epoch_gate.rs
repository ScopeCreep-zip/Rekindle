//! The rendezvous at which the read task takes a rotation's keys.
//!
//! The peer may seal the packet after its ROTATE_COMMIT under the next
//! epoch's keys, and those keys exist only once the Control lane has
//! handled that frame. So the read task, having delivered a rotation frame
//! (ROTATE_INIT or ROTATE_COMMIT), reads nothing further until the Control
//! lane answers for it: the next epoch's inbound keys, or nothing when the
//! frame changed none (refused, or passed over in favour of the other
//! end's rotation). One answer per rotation frame, in order.
//!
//! The read task does not wait on the gate itself: it looks
//! ([`EpochGate::take`]) and, finding nothing, waits on its wake
//! (`io::wake`), which the installer raises with every answer and when it
//! goes. The Control lane holds the [`EpochInstaller`]; when it ends, the
//! installer goes with it and a waiting read task is released.

use std::sync::Arc;

use super::encode::EpochKeys;
use super::wake::ReadWake;

/// The next epoch's inbound keys.
pub struct EpochInstall {
    pub epoch: u8,
    pub keys: EpochKeys,
}

/// The Control lane's end: answers the read task for each rotation frame.
pub struct EpochInstaller {
    /// `None` only while the installer is being dropped.
    answers: Option<crossbeam::channel::Sender<Option<EpochInstall>>>,
    wake: Arc<ReadWake>,
}

/// The read task's end.
pub struct EpochGate(crossbeam::channel::Receiver<Option<EpochInstall>>);

/// What the read task finds at the gate.
pub enum Answer {
    /// The rotation frame's answer: keys to install, or none.
    Given(Option<EpochInstall>),
    /// No answer yet.
    Pending,
    /// The Control lane has ended.
    Closed,
}

/// The two ends of one connection's gate; `wake` is the read task's.
#[must_use]
pub(crate) fn epoch_gate(wake: Arc<ReadWake>) -> (EpochInstaller, EpochGate) {
    // One rotation frame is unanswered at a time: the read task waits at
    // each.
    let (answers, gate) = crossbeam::channel::bounded(1);
    (EpochInstaller { answers: Some(answers), wake }, EpochGate(gate))
}

impl EpochInstaller {
    /// Answer the read task for the rotation frame just handled.
    pub fn answer(&self, install: Option<EpochInstall>) {
        if let Some(answers) = &self.answers {
            // A read task that has ended waits on nothing.
            let _ = answers.send(install);
        }
        self.wake.raise();
    }
}

impl Drop for EpochInstaller {
    fn drop(&mut self) {
        // Closed first, so the read task woken by the raise finds it so.
        drop(self.answers.take());
        self.wake.raise();
    }
}

impl EpochGate {
    /// The answer to the rotation frame just delivered, if it is in.
    pub fn take(&self) -> Answer {
        match self.0.try_recv() {
            Ok(install) => Answer::Given(install),
            Err(crossbeam::channel::TryRecvError::Empty) => Answer::Pending,
            Err(crossbeam::channel::TryRecvError::Disconnected) => Answer::Closed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> (Arc<ReadWake>, EpochInstaller, EpochGate) {
        let wake = ReadWake::new().unwrap();
        wake.want(true);
        let (installer, gate) = epoch_gate(Arc::clone(&wake));
        (wake, installer, gate)
    }

    #[test]
    fn an_answer_is_there_to_take_and_raises_the_read_tasks_wake() {
        let (wake, installer, gate) = gate();
        assert!(matches!(gate.take(), Answer::Pending));
        assert!(!wake.is_raised());
        installer.answer(None);
        assert!(wake.is_raised());
        assert!(matches!(gate.take(), Answer::Given(None)));
        assert!(matches!(gate.take(), Answer::Pending), "one answer per rotation frame");
    }

    #[test]
    fn an_installer_that_goes_closes_the_gate_and_raises_the_wake() {
        let (wake, installer, gate) = gate();
        drop(installer);
        assert!(wake.is_raised());
        assert!(matches!(gate.take(), Answer::Closed));
    }
}
