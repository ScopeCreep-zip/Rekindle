use super::*;

const ACTIONS_RS: &str = r"
pub enum SkinAction {
    DragWindow,
    Resize(Edge),
    GroupPage { group: u16, page: u16 },
    LogOff,
}
";

const OUTCOMES_RS: &str = r#"
use rekindle_types::dto::skin_action::SkinAction as A;
pub fn outcome(action: &A) -> ActionOutcome {
    match action {
        A::DragWindow | A::Resize(_) => toggles("window", "moves"),
        A::GroupPage { .. } => toggles("page", "shown page"),
        A::LogOff => review("logOff"),
    }
}
"#;

const TABLE_RS: &str = r"
use rekindle_types::dto::skin_action::SkinAction as A;
pub fn samples() -> Vec<A> {
    vec![A::DragWindow, A::Resize(Edge::Left), A::GroupPage { group: 1, page: 0 }, A::LogOff]
}
";

const ORACLE_TS: &str =
    r"const response = await fetch(`http://127.0.0.1:${port}/wdio/skin-outcomes`);";

fn run(outcomes: &str, table: &str, oracle: &str) -> Vec<String> {
    let src = Sources {
        outcomes,
        table,
        oracle,
    };
    missing(&variants(), &src).unwrap_or_else(|e| vec![e.to_string()])
}

fn variants() -> Vec<String> {
    actions(ACTIONS_RS).unwrap_or_default()
}

#[test]
fn the_registry_parses() {
    assert_eq!(variants(), ["DragWindow", "Resize", "GroupPage", "LogOff"]);
}

#[test]
fn a_row_and_a_sample_for_every_action_passes() {
    let h = run(OUTCOMES_RS, TABLE_RS, ORACLE_TS);
    assert!(h.is_empty(), "{h:?}");
}

#[test]
fn an_action_with_no_row_or_no_sample_fails() {
    let no_row = OUTCOMES_RS.replace("        A::LogOff => review(\"logOff\"),\n", "");
    let h = run(&no_row, TABLE_RS, ORACLE_TS);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(h[0].contains("no arm naming `SkinAction::LogOff`"), "{h:?}");
    let no_sample = TABLE_RS.replace(", A::LogOff]", "]");
    let h = run(OUTCOMES_RS, &no_sample, ORACLE_TS);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(
        h[0].contains("`fn samples` lacks `SkinAction::LogOff`"),
        "{h:?}"
    );
}

#[test]
fn a_wildcard_arm_fails() {
    let wild = OUTCOMES_RS.replace("A::LogOff => review", "_ => review");
    let h = run(&wild, TABLE_RS, ORACLE_TS);
    assert!(h.iter().any(|x| x.contains("wildcard arm")), "{h:?}");
}

#[test]
fn an_oracle_that_does_not_read_the_table_fails() {
    let h = run(
        OUTCOMES_RS,
        TABLE_RS,
        "function oracle() { return undefined; }",
    );
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(
        h[0].contains("does not read the served outcome table"),
        "{h:?}"
    );
}

#[test]
fn a_missing_table_fails_with_its_path() {
    let root = std::env::temp_dir().join("e2e-parity-outcomes-empty-root");
    let h = check(&root).unwrap_or_default();
    assert_eq!(h.len(), 2, "{h:?}");
    assert!(h[0].starts_with(OUTCOMES), "{h:?}");
    assert!(h[1].starts_with(OUTCOME_TABLE), "{h:?}");
}
