use std::path::Path;

use super::{case_titles, check_known_intermittent, title_names, Part};

fn text(s: &str) -> Part {
    Part::Text(s.to_owned())
}

#[test]
fn reads_each_case_title_as_declared() {
    let source = r#"
describe("a suite", () => {
  it("Bob's card offers Join", async () => {});
  it('the "quoted" case', async () => {});
  it(`${file}: Cara's row keeps it`, async () => {});
  await wait(it("not a case"));
  split("x").fit("no");
  const n = notit("no");
});
"#;
    let titles = case_titles(source);
    assert_eq!(titles[0], vec![text("Bob's card offers Join")]);
    assert_eq!(titles[1], vec![text("the \"quoted\" case")]);
    assert_eq!(titles[2], vec![Part::Hole, text(": Cara's row keeps it")]);
    assert_eq!(titles[3], vec![text("not a case")]);
    assert_eq!(titles.len(), 4, "fit( and notit( are not it(");
}

#[test]
fn a_template_hole_takes_the_failing_value_or_a_star() {
    let template = vec![Part::Hole, text(": Cara's row keeps it")];
    assert!(title_names(&template, "*: Cara's row keeps it"));
    assert!(
        title_names(&template, "onyx: Cara's row keeps it"),
        "an entry for one pack names it"
    );
    assert!(
        !title_names(&template, ": Cara's row keeps it"),
        "a hole is never empty"
    );
    assert!(!title_names(&template, "*: Cara's row keeps it, and more"));
    let literal = vec![text("Bob's card offers Join")];
    assert!(title_names(&literal, "Bob's card offers Join"));
    assert!(!title_names(&literal, "Bob's card offers *"));
    let middle = vec![text("Cara can "), Part::Hole, text(" with Bob offline")];
    assert!(title_names(&middle, "Cara can * with Bob offline"));
    assert!(title_names(&middle, "Cara can leave with Bob offline"));
    assert!(!title_names(&middle, "Cara may leave with Bob offline"));
}

#[test]
fn the_checked_in_registry_names_real_specs_cases_and_owners() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits in the workspace");
    check_known_intermittent(root).expect("every registry entry is real");
}

#[test]
fn an_entry_for_a_missing_case_or_without_an_owner_fails() {
    let root = std::env::temp_dir().join(format!("known-intermittent-{}", std::process::id()));
    let specs = root.join("e2e/app/specs/solo");
    std::fs::create_dir_all(&specs).expect("temp specs");
    std::fs::write(
        specs.join("a.e2e.ts"),
        "it(\"the real case\", async () => {});\n",
    )
    .expect("spec");
    let write = |entries: &str| {
        std::fs::write(
            root.join("e2e/app/known-intermittent.json"),
            format!("{{\"entries\":[{entries}]}}"),
        )
        .expect("registry");
    };
    let entry = |test: &str, owner: &str| {
        format!(
            r#"{{"id":"x","spec":"solo/a.e2e.ts","test":"{test}","signature":"s","cause":"c","owner":"{owner}","platform":"linux","rate":"r","cascade":false,"confirmed":true}}"#
        )
    };
    write(&entry("the real case", "E7.14"));
    assert!(check_known_intermittent(&root).is_ok());
    write(&entry("a renamed case", "E7.14"));
    assert!(
        check_known_intermittent(&root).is_err(),
        "a case the spec no longer declares"
    );
    write(&entry("the real case", " "));
    assert!(check_known_intermittent(&root).is_err(), "no owner");
    write(&entry("the real case", "E7.14").replace("solo/a.e2e.ts", "solo/gone.e2e.ts"));
    assert!(
        check_known_intermittent(&root).is_err(),
        "a spec file that does not exist"
    );
    let twice = format!(
        "{},{}",
        entry("the real case", "E7.14"),
        entry("the real case", "E7.14")
    );
    write(&twice);
    assert!(check_known_intermittent(&root).is_err(), "an id used twice");
    std::fs::remove_dir_all(&root).expect("clean up");
}
