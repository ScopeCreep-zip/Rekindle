//! The one transition: a thing that was given another place slides to it.
//! Where each thing is drawn is a function of where it was, where it goes
//! and the time handed in. State is never in transit: what a key or a
//! pointer acts on is where things go, and only the picture is on its way.

use std::collections::BTreeMap;
use std::time::Duration;

use ratatui::layout::Rect;

/// How long a slide takes.
pub const SLIDE: Duration = Duration::from_millis(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slide {
    from: Rect,
    began: Duration,
}

/// Where things are drawn while they move to where they are.
#[derive(Debug, Clone)]
pub struct Motions<K> {
    /// The area everything is placed in. Another one is another screen.
    stage: Rect,
    /// Where each thing is.
    placed: BTreeMap<K, Rect>,
    /// The things on their way there.
    sliding: BTreeMap<K, Slide>,
    /// Nothing slides: everything is drawn where it is.
    still: bool,
}

/// How far a slide is after `elapsed`, in thousandths: fast at first and
/// slowing into place.
fn progress(elapsed: Duration) -> u64 {
    let whole = SLIDE.as_micros().max(1);
    let part = elapsed.as_micros().min(whole) * 1000 / whole;
    let left = 1000 - u64::try_from(part).unwrap_or(1000);
    1000 - left * left * left / 1_000_000
}

#[derive(Clone, Copy)]
enum Rounding {
    Origin,
    Extent,
}

/// Origins round down and extents up. Complementary rounding keeps a fixed
/// far edge fixed, including a sheet growing from zero height at the bottom.
/// Rounding both to nearest can add a cell beyond that edge at half steps.
fn between(from: u16, to: u16, thousandths: u64, rounding: Rounding) -> u16 {
    let (from, to) = (i64::from(from), i64::from(to));
    let part = i64::try_from(thousandths.min(1000)).unwrap_or(1000);
    let bias = match rounding {
        Rounding::Origin => 0,
        Rounding::Extent => 999,
    };
    let at = from + ((to - from) * part + bias).div_euclid(1000);
    u16::try_from(at).unwrap_or(u16::MAX)
}

impl<K: Ord + Clone> Motions<K> {
    /// `still` draws everything where it is, for someone who asked for no
    /// motion: the end of every slide, at once.
    #[must_use]
    pub const fn new(still: bool) -> Self {
        Self {
            stage: Rect::ZERO,
            placed: BTreeMap::new(),
            sliding: BTreeMap::new(),
            still,
        }
    }

    /// Seed an entrance before settling its destination. Hit testing can use
    /// `at` to follow the rendered bounds throughout the transition.
    pub fn introduce(&mut self, stage: Rect, key: K, from: Rect) {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.placed.entry(key) {
            self.stage = stage;
            entry.insert(from);
        }
    }

    /// Take where everything is at `now`. A thing whose place changed
    /// slides there from where it is drawn. A new thing is in place at
    /// once, and so is everything when `stage` is another: a screen that
    /// changed size has nowhere to slide from.
    pub fn settle(&mut self, stage: Rect, placed: &[(K, Rect)], now: Duration) {
        self.sliding
            .retain(|_, slide| now.saturating_sub(slide.began) < SLIDE);
        let same_stage = stage == self.stage;
        self.stage = stage;
        let mut sliding = BTreeMap::new();
        if same_stage && !self.still {
            for (key, to) in placed {
                let Some(from) = self.at(key, now).filter(|drawn| drawn != to) else {
                    continue;
                };
                // One that is on its way to the same place goes on.
                let slide = match self.sliding.get(key) {
                    Some(slide) if self.placed.get(key) == Some(to) => *slide,
                    _ => Slide { from, began: now },
                };
                sliding.insert(key.clone(), slide);
            }
        }
        self.sliding = sliding;
        self.placed = placed.iter().cloned().collect();
    }

    /// Where `key` is drawn at `now`; `None` for what was never placed.
    #[must_use]
    pub fn at(&self, key: &K, now: Duration) -> Option<Rect> {
        let to = *self.placed.get(key)?;
        let Some(slide) = self.sliding.get(key) else {
            return Some(to);
        };
        let elapsed = now.saturating_sub(slide.began);
        if elapsed >= SLIDE {
            return Some(to);
        }
        let part = progress(elapsed);
        let from = slide.from;
        Some(Rect {
            x: between(from.x, to.x, part, Rounding::Origin),
            y: between(from.y, to.y, part, Rounding::Origin),
            width: between(from.width, to.width, part, Rounding::Extent),
            height: between(from.height, to.height, part, Rounding::Extent),
        })
    }

    /// Whether anything is still on its way at `now`, so that another
    /// frame is owed. Nothing is owed while everything is in place.
    #[must_use]
    pub fn moving(&self, now: Duration) -> bool {
        self.sliding
            .values()
            .any(|slide| now.saturating_sub(slide.began) < SLIDE)
    }
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
