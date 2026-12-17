//! Tie breaking for competing rings of the same held group.

/// What to do when another call's fresh offer arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glare {
    Keep,
    Replace,
    CloseBoth,
}

#[must_use]
pub fn compete(held: &str, arriving: &str) -> Glare {
    use std::cmp::Ordering;
    match arriving.cmp(held) {
        Ordering::Less => Glare::Keep,
        Ordering::Greater => Glare::Replace,
        Ordering::Equal => Glare::CloseBoth,
    }
}

#[cfg(test)]
#[path = "glare_tests.rs"]
mod tests;
