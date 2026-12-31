use rekindle_client::ClientError;

use super::{exit_code, remediation, to_json};

#[test]
fn this_binary_is_the_cli_the_frontends_name() {
    assert_eq!(env!("CARGO_BIN_NAME"), rekindle_client::CLI_BIN);
}

#[test]
fn what_the_daemon_does_not_serve_exits_69() {
    let err = anyhow::anyhow!(ClientError::Daemon {
        code: 501,
        message: "not served here".into(),
        remediation: None,
    });
    assert_eq!(exit_code(&err), 69);
}

#[test]
fn the_daemons_remediation_wins() {
    let err = anyhow::anyhow!(ClientError::Daemon {
        code: 503,
        message: "resume failed".into(),
        remediation: Some("check the network".into()),
    });
    assert_eq!(remediation(&err).as_deref(), Some("check the network"));
    assert_eq!(exit_code(&err), 4);
}

#[test]
fn local_hints_name_this_binary() {
    let err = anyhow::anyhow!(ClientError::Timeout { secs: 5 });
    assert_eq!(
        remediation(&err).as_deref(),
        Some(concat!("run: ", cmd!("status")))
    );
    assert_eq!(exit_code(&err), 2);
}

#[test]
fn a_disconnect_names_the_request_and_exits_nonzero() {
    let err = anyhow::anyhow!(ClientError::ConnectionLost {
        request: "CommunitySetDisplayName",
    });
    let json = to_json(&err);
    assert_eq!(exit_code(&err), 4);
    assert_eq!(
        json["error"]["message"],
        "daemon connection lost while waiting for CommunitySetDisplayName"
    );
    assert_eq!(json["error"]["exit_code"], 4);
}
