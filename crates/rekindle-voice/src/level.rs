//! How loud somebody is, in steps an eye can tell apart. It is measured on
//! the samples that are sent or played, so what is shown is what is heard.

/// The peak amplitude each step begins at: −50, −38, −26 and −14 dBFS.
/// Below the first is silence, step 0.
const LEVEL_STEPS: [f32; 4] = [0.0032, 0.0126, 0.0501, 0.1995];

/// The frames one reading is taken over: 200 ms of 20 ms frames. A meter
/// that changes faster is noise to look at and to send.
const LEVEL_WINDOW: u8 = 10;

/// The level of one voice.
#[derive(Debug, Default)]
pub struct LevelMeter {
    peak: f32,
    frames: u8,
    told: u8,
}

impl LevelMeter {
    /// Take a frame. Returns the step, 0 to 4, when a window ended on
    /// another one than was told last.
    pub fn note(&mut self, samples: &[f32]) -> Option<u8> {
        self.peak = samples
            .iter()
            .fold(self.peak, |peak, sample| peak.max(sample.abs()));
        self.frames += 1;
        if self.frames < LEVEL_WINDOW {
            return None;
        }
        let reached = LEVEL_STEPS
            .iter()
            .filter(|step| self.peak >= **step)
            .count();
        let step = u8::try_from(reached).unwrap_or(u8::MAX);
        (self.peak, self.frames) = (0.0, 0);
        (step != self.told).then(|| {
            self.told = step;
            step
        })
    }

    /// The voice stopped: whoever is told so knows that it is silent.
    pub fn stop(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
#[path = "level_tests.rs"]
mod tests;
