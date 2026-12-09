//! A test seam on the signal worker's wake-up: a closure run at each
//! `SignalState::poke`, so a test reads what the Host holds at the moment
//! it pokes, with no race against the worker (plan SK2-N4: a press handed
//! to a launcher records its view, then pokes once).

/// The closure run at each poke, when a test set one.
#[derive(Default)]
pub(crate) struct PokeProbe(parking_lot::Mutex<Option<Box<dyn Fn() + Send + Sync>>>);

impl PokeProbe {
    pub(crate) fn set(&self, probe: impl Fn() + Send + Sync + 'static) {
        *self.0.lock() = Some(Box::new(probe));
    }

    pub(crate) fn run(&self) {
        if let Some(probe) = self.0.lock().as_ref() {
            probe();
        }
    }
}

impl std::fmt::Debug for PokeProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PokeProbe")
            .field(&self.0.lock().is_some())
            .finish()
    }
}
