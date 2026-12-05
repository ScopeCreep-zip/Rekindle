use super::{parse, Sample};

#[test]
fn a_sample_parses_and_a_page_without_the_script_is_none() {
    let reply = r#"{"resize":3,"mutation":0,"frames":60,"focus":1,"scroll":0,
        "longTasks":null,"sites":["frames assets/index.js:12 x60"]}"#;
    assert_eq!(
        parse(reply),
        Some(Sample {
            resize: 3,
            mutation: 0,
            frames: 60,
            focus: 1,
            scroll: 0,
            long_tasks: None,
            sites: vec!["frames assets/index.js:12 x60".into()],
        })
    );
    assert_eq!(parse("null"), None);
}
