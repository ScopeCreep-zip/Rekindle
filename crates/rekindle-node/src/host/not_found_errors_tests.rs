//! Defect 165: a community-area "not found" error names what it could not
//! find, never the value it was asked for. The value is a community's
//! record key or its user-chosen name, a channel's id or name, or a
//! thread's id, and an error's message reaches the user (a window's toast or
//! member panel, the CLI), where neither a record id nor a user-chosen name
//! may appear.

use crate::daemon::dispatch::community::handle_members;
use crate::daemon::DaemonState;
use rekindle_ipc::protocol::IpcResponse;

use super::{create_ann, offline_host};

/// The message of `answer`, an error.
fn refusal(answer: IpcResponse) -> String {
    match answer {
        IpcResponse::Error { message, .. } => message,
        other => panic!("not a refusal: {other:?}"),
    }
}

/// A community the Host does not hold, asked for by record key or by name:
/// the refusal says "community not found" and holds neither.
#[tokio::test]
async fn a_missing_community_is_refused_without_its_key_or_name() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    // An unlocked identity holding no community.
    create_ann(&host).await;
    let key = "VLD0:aX05ygiq6yrbtF4gQaBv0qKFdOwtRdq0w";
    let name = "Refusal Hall 20835";
    for target in [key, name] {
        let message = refusal(handle_members(&host.ctx, DaemonState::Operational, target).await);
        assert_eq!(message, "community not found");
        assert!(
            !message.contains(target),
            "the refusal holds what was asked for"
        );
    }
    host.shutdown().await.unwrap();
}

/// Every Rust file under `dir`, recursively.
fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// No community, channel or thread "not found" error in the Host's source
/// formats in the value it was asked for: the siblings of the community
/// refusal stay as bare as it is.
#[test]
fn no_community_not_found_error_formats_in_what_it_was_asked_for() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut found = Vec::new();
    for file in files.iter().filter(|f| {
        let name = f.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        !name.ends_with("_tests.rs") && name != "tests.rs"
    }) {
        let text = std::fs::read_to_string(file).unwrap();
        for (number, line) in text.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            let about_a_community = ["community", "channel", "thread"]
                .iter()
                .any(|kind| code.contains(kind));
            if about_a_community && code.contains("not found") && code.contains("format!(") {
                found.push(format!(
                    "{}:{}",
                    file.strip_prefix(&src).unwrap().display(),
                    number + 1
                ));
            }
        }
    }
    assert_eq!(
        found,
        Vec::<String>::new(),
        "errors that format in their target"
    );
}
