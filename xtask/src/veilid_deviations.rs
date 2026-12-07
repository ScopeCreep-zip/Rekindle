//! Recorded security deviations from the packaged Veilid 0.5.8 lock
//! (ADR 0025): a crate in Veilid's resolved graph may sit at a newer patch
//! release than the packaged lock only when that release fixes a RustSec
//! advisory. Each entry names the crate, the packaged and resolved
//! versions, the advisory ids and a review-by date, and goes stale (an
//! error) once the lock no longer resolves it, the packaged lock has
//! moved, or the date has passed.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;

/// Where the entries live, beside the contract workspace.
pub(crate) const FILE: &str = "contract/veilid/security-deviations.toml";

#[derive(Deserialize)]
struct Entries {
    #[serde(default)]
    deviation: Vec<Deviation>,
}

#[derive(Deserialize, Debug, Clone)]
pub(crate) struct Deviation {
    #[serde(rename = "crate")]
    pub(crate) name: String,
    pub(crate) packaged: semver::Version,
    pub(crate) resolved: semver::Version,
    pub(crate) advisories: Vec<String>,
    pub(crate) review_by: String,
}

/// The validated entries.
pub(crate) struct Deviations {
    entries: Vec<Deviation>,
}

/// A calendar date, compared field by field.
pub(crate) type Date = (i64, u32, u32);

impl Deviations {
    /// Read and validate [`FILE`] against the packaged lock's versions of
    /// each crate (`packaged`) on `today`. A missing file holds no entries.
    pub(crate) fn load(
        root: &Path,
        packaged: &dyn Fn(&str) -> Vec<semver::Version>,
        today: Date,
    ) -> Result<Self> {
        let path = root.join(FILE);
        if !path.exists() {
            return Ok(Self {
                entries: Vec::new(),
            });
        }
        let text = std::fs::read_to_string(&path).with_context(|| format!("read {FILE}"))?;
        Self::parse(&text, packaged, today)
    }

    pub(crate) fn parse(
        text: &str,
        packaged: &dyn Fn(&str) -> Vec<semver::Version>,
        today: Date,
    ) -> Result<Self> {
        let entries: Entries =
            toml_edit::de::from_str(text).with_context(|| format!("parse {FILE}"))?;
        for entry in &entries.deviation {
            validate(entry, &packaged(&entry.name), today)
                .with_context(|| format!("{FILE}: {} {}", entry.name, entry.resolved))?;
        }
        Ok(Self {
            entries: entries.deviation,
        })
    }

    /// The entry that allows `name` at `resolved` where the packaged lock
    /// has `packaged`.
    pub(crate) fn find(&self, name: &str, packaged: &str, resolved: &str) -> Option<usize> {
        self.entries.iter().position(|entry| {
            entry.name == name
                && entry.packaged.to_string() == packaged
                && entry.resolved.to_string() == resolved
        })
    }

    /// Fail for every entry a lock walk did not use: the lock no longer
    /// resolves the listed version.
    pub(crate) fn unused(&self, file: &str, used: &BTreeSet<usize>) -> usize {
        let mut stale = 0;
        for (index, entry) in self.entries.iter().enumerate() {
            if !used.contains(&index) {
                eprintln!(
                    "{file}: stale security deviation: {} {} is not resolved in Veilid's graph ({FILE})",
                    entry.name, entry.resolved
                );
                stale += 1;
            }
        }
        stale
    }
}

fn validate(entry: &Deviation, packaged: &[semver::Version], today: Date) -> Result<()> {
    ensure!(
        !entry.advisories.is_empty(),
        "a security deviation needs at least one advisory id"
    );
    for id in &entry.advisories {
        ensure!(is_advisory_id(id), "{id} is not a RustSec advisory id");
    }
    ensure!(
        packaged.contains(&entry.packaged),
        "the packaged lock no longer resolves {} {}: the deviation is stale",
        entry.name,
        entry.packaged
    );
    ensure!(
        packaged.iter().all(|v| v < &entry.resolved),
        "the packaged lock has caught up with {} {}: remove the deviation",
        entry.name,
        entry.resolved
    );
    ensure!(
        compatible(&entry.packaged, &entry.resolved),
        "{} is not a semver-compatible upgrade of {}",
        entry.resolved,
        entry.packaged
    );
    let review = parse_date(&entry.review_by)?;
    ensure!(
        today <= review,
        "review-by date {} has passed",
        entry.review_by
    );
    Ok(())
}

/// Inside the packaged version's caret range: what Cargo may resolve for
/// a dependent that accepted the packaged release.
fn compatible(packaged: &semver::Version, resolved: &semver::Version) -> bool {
    resolved > packaged
        && resolved.pre.is_empty()
        && resolved.major == packaged.major
        && (packaged.major > 0 || resolved.minor == packaged.minor)
}

fn is_advisory_id(id: &str) -> bool {
    let mut parts = id.split('-');
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some("RUSTSEC"), Some(year), Some(number), None)
            if year.len() == 4
                && number.len() == 4
                && year.chars().chain(number.chars()).all(|c| c.is_ascii_digit())
    )
}

fn parse_date(text: &str) -> Result<Date> {
    let mut parts = text.split('-');
    let (Some(y), Some(m), Some(d), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        bail!("review_by {text} is not YYYY-MM-DD");
    };
    let date = (y.parse()?, m.parse()?, d.parse()?);
    ensure!(
        (1..=12).contains(&date.1) && (1..=31).contains(&date.2),
        "review_by {text} is not a date"
    );
    Ok(date)
}

/// Today's UTC date (Howard Hinnant's `civil_from_days`).
pub(crate) fn today() -> Date {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

#[cfg(test)]
#[path = "veilid_deviations_tests.rs"]
mod tests;
