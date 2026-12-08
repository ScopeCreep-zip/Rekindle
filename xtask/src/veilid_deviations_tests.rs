use super::*;

const TODAY: Date = (2026, 12, 7);

fn packaged(name: &str) -> Vec<semver::Version> {
    match name {
        "serde_json" => vec![semver::Version::new(1, 0, 151)],
        "zero" => vec![semver::Version::new(0, 4, 2)],
        _ => Vec::new(),
    }
}

fn entry(name: &str, packaged: &str, resolved: &str, advisories: &str, review_by: &str) -> String {
    format!(
        "[[deviation]]\ncrate = \"{name}\"\npackaged = \"{packaged}\"\nresolved = \"{resolved}\"\nadvisories = [{advisories}]\nreview_by = \"{review_by}\"\n"
    )
}

fn parse(text: &str) -> Result<Deviations> {
    Deviations::parse(text, &packaged, TODAY)
}

#[test]
fn a_recorded_patch_release_with_an_advisory_is_accepted() {
    let text = entry(
        "serde_json",
        "1.0.151",
        "1.0.157",
        "\"RUSTSEC-2026-0650\"",
        "2027-03-01",
    );
    let deviations = parse(&text).unwrap();
    assert_eq!(deviations.find("serde_json", "1.0.151", "1.0.157"), Some(0));
    assert_eq!(deviations.find("serde_json", "1.0.151", "1.0.158"), None);
    assert_eq!(deviations.find("serde", "1.0.151", "1.0.157"), None);
}

#[test]
fn an_entry_without_an_advisory_id_is_refused() {
    for advisories in ["", "\"GHSA-xxxx-yyyy-zzzz\"", "\"RUSTSEC-26-0650\""] {
        let text = entry("serde_json", "1.0.151", "1.0.157", advisories, "2027-03-01");
        assert!(
            parse(&text).is_err(),
            "advisories [{advisories}] must be refused"
        );
    }
}

#[test]
fn a_stale_entry_fails() {
    let past = entry(
        "serde_json",
        "1.0.151",
        "1.0.157",
        "\"RUSTSEC-2026-0650\"",
        "2026-12-06",
    );
    assert!(parse(&past).is_err(), "a passed review date is stale");
    let moved = entry(
        "serde_json",
        "1.0.150",
        "1.0.157",
        "\"RUSTSEC-2026-0650\"",
        "2027-03-01",
    );
    assert!(
        parse(&moved).is_err(),
        "a packaged version the lock no longer has is stale"
    );
    let caught_up = entry(
        "serde_json",
        "1.0.151",
        "1.0.151",
        "\"RUSTSEC-2026-0650\"",
        "2027-03-01",
    );
    assert!(
        parse(&caught_up).is_err(),
        "a resolved version the packaged lock reaches is stale"
    );

    let text = entry(
        "serde_json",
        "1.0.151",
        "1.0.157",
        "\"RUSTSEC-2026-0650\"",
        "2027-03-01",
    );
    let deviations = parse(&text).unwrap();
    assert_eq!(deviations.unused("Cargo.lock", &BTreeSet::new()), 1);
    assert_eq!(deviations.unused("Cargo.lock", &BTreeSet::from([0])), 0);
}

#[test]
fn only_a_release_inside_the_packaged_caret_range_is_allowed() {
    for (name, from, to) in [
        ("serde_json", "1.0.151", "2.0.0"),
        ("serde_json", "1.0.151", "1.0.158-rc.1"),
        ("zero", "0.4.2", "0.5.0"),
    ] {
        let text = entry(name, from, to, "\"RUSTSEC-2026-0650\"", "2027-03-01");
        assert!(
            parse(&text).is_err(),
            "{name} {from} -> {to} must be refused"
        );
    }
    let text = entry(
        "zero",
        "0.4.2",
        "0.4.9",
        "\"RUSTSEC-2026-0650\"",
        "2027-03-01",
    );
    assert!(parse(&text).is_ok());
}

#[test]
fn today_is_a_calendar_date() {
    let (year, month, day) = today();
    assert!(year >= 2026 && (1..=12).contains(&month) && (1..=31).contains(&day));
}
