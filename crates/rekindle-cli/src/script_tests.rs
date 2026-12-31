use super::*;

#[tokio::test]
async fn missing_scope_fails_before_reading_the_script_or_connecting() {
    let args = ScriptArgs {
        file: "absent.lua".into(),
        args: Vec::new(),
        worker: false,
    };
    let error = run(&args, None).await.unwrap_err();
    assert!(error.to_string().contains("requires --agent"));
}

#[test]
fn worker_removes_resume_authority_and_preserves_literal_arguments() {
    let args = ScriptArgs {
        file: "program with spaces.lua".into(),
        args: vec!["$(not-a-command)".into(), "--agent=client".into()],
        worker: false,
    };
    let command = worker_command(std::path::Path::new("rekindle"), &args, "reader");
    assert!(command
        .as_std()
        .get_envs()
        .any(|(key, value)| { key == "OSC7577_TOKEN" && value.is_none() }));
    let actual: Vec<_> = command.as_std().get_args().collect();
    assert_eq!(
        actual,
        [
            "--agent",
            "reader",
            "--no-input",
            "do",
            "--worker",
            "program with spaces.lua",
            "--",
            "$(not-a-command)",
            "--agent=client",
        ]
    );
}

#[test]
fn a_logged_line_is_one_line_and_commands_no_terminal() {
    assert_eq!(line("INFO", "a\nb\tc"), "INFO a\\nb\tc");
    assert_eq!(
        line("WARN", "\u{1b}]52;c;aGk=\u{7}"),
        "WARN \\u{1b}]52;c;aGk=\\u{7}"
    );
    let long = line("INFO", &"é".repeat(MAX_LOG_LINE + 3));
    assert!(long.ends_with("é… (3 more characters)"), "{long}");
}
