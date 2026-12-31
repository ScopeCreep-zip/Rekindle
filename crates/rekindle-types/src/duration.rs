//! A length of time as a person writes and reads it. Every client reads
//! one here; how long one may be is for whoever takes it to say.

/// Units a length is worded in, longest first: seconds, singular, plural,
/// short suffix.
pub(crate) const UNITS: [(u32, &str, &str, &str); 5] = [
    (7 * 24 * 60 * 60, "week", "weeks", "w"),
    (24 * 60 * 60, "day", "days", "d"),
    (60 * 60, "hour", "hours", "h"),
    (60, "minute", "minutes", "m"),
    (1, "second", "seconds", "s"),
];

/// `text` in seconds: "90m", "1d 6h", "2 weeks". `None` for text that is no
/// length of time, and for a number without a unit, which is not guessed.
#[must_use]
pub fn parse(text: &str) -> Option<u64> {
    let text = text.trim().to_ascii_lowercase();
    let mut rest = text.as_str();
    let mut seconds = None;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let (count, after) = rest.split_at(digits);
        let after = after.trim_start();
        let end = after
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(after.len());
        let (named, after) = after.split_at(end);
        let (length, ..) = UNITS
            .iter()
            .find(|(_, one, many, short)| [*one, *many, *short].contains(&named))?;
        let count: u64 = count.parse().ok()?;
        let more = count.checked_mul(u64::from(*length))?;
        seconds = Some(seconds.unwrap_or(0_u64).checked_add(more)?);
        rest = after.trim_start();
    }
    seconds
}

#[cfg(test)]
#[path = "duration_tests.rs"]
mod tests;
