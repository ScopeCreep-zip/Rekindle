//! The shape every state machine here shares.

/// One step of a machine: the next state, and what the caller must do.
///
/// Machines take themselves by value and never touch the outside, so each
/// path through one is tested without a terminal, a clock or a Host.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "the next state and its effects are the whole result"]
pub struct Step<S, E> {
    pub next: S,
    pub effects: Vec<E>,
}

impl<S, E> Step<S, E> {
    /// Go to `next` with nothing to do.
    pub const fn to(next: S) -> Self {
        Self {
            next,
            effects: Vec::new(),
        }
    }

    /// Also do `effect`.
    pub fn with(mut self, effect: E) -> Self {
        self.effects.push(effect);
        self
    }
}
