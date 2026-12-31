use serde_json::json;
use serde_json::value::RawValue;

use super::Call;

#[test]
fn a_line_is_a_call_with_its_input_as_it_was_written() {
    let line = r#"{"id":"a","method":"dm.typing","input":{"message": "x"}}"#;
    let call: Call<'_> = serde_json::from_str(line).expect("a call");
    assert_eq!(call.id, json!("a"));
    assert_eq!(call.method, "dm.typing");
    assert_eq!(call.input.map(RawValue::get), Some(r#"{"message": "x"}"#));
    let bare: Call<'_> =
        serde_json::from_str(r#"{"id":1,"method":"node.status"}"#).expect("a call");
    assert!(bare.input.is_none());
}

#[test]
fn a_line_that_is_no_call_is_none() {
    for line in [
        "",
        "[]",
        r#"{"id":1}"#,
        r#"{"method":"node.status"}"#,
        r#"{"id":1,"method":"node.status","inputs":{}}"#,
    ] {
        assert!(serde_json::from_str::<Call<'_>>(line).is_err(), "{line:?}");
    }
}

/// A caller finds the message where every command puts it, once.
#[test]
fn a_failure_is_the_error_itself() {
    let failed = crate::api::failure(&anyhow::anyhow!("no"));
    assert_eq!(failed["message"], json!("no"));
    assert_eq!(failed["exit_code"], json!(1));
}
