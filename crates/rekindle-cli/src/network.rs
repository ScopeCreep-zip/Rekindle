//! Network and status commands.

use rekindle_ipc::protocol::{host, IpcRequest};

use crate::cli::NetworkCmd;
use crate::helpers;
use crate::output::OutputMode;
use crate::output::{format, table};
use rekindle_client::DaemonClient;

fn dir_size(path: &std::path::Path) -> u64 {
    fn walk(path: &std::path::Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(path) else {
            return 0;
        };
        entries
            .filter_map(std::result::Result::ok)
            .map(|e| {
                let Ok(meta) = e.metadata() else { return 0 };
                if meta.is_file() {
                    meta.len()
                } else if meta.is_dir() {
                    walk(&e.path())
                } else {
                    0
                }
            })
            .sum()
    }
    walk(path)
}

/// How often `status --watch` asks again.
const WATCH_PERIOD: std::time::Duration = std::time::Duration::from_secs(2);

/// `status`: once, or with `--watch` until Ctrl-C.
pub async fn cmd_status(
    client: &DaemonClient,
    args: &crate::cli::StatusArgs,
    mode: OutputMode,
) -> anyhow::Result<()> {
    if !args.watch {
        return show_status(client, args, mode).await;
    }
    // A status for each line, for whoever reads the stream.
    let mode = if mode.is_structured() {
        OutputMode::Jsonl
    } else {
        mode
    };
    loop {
        show_status(client, args, mode).await?;
        tokio::select! {
            biased;
            interrupt = tokio::signal::ctrl_c() => return Ok(interrupt?),
            () = tokio::time::sleep(WATCH_PERIOD) => {}
        }
        if !mode.is_structured() {
            format::print_text("")?;
        }
    }
}

/// The status now: compact, or with every check (`--doctor`).
async fn show_status(
    client: &DaemonClient,
    args: &crate::cli::StatusArgs,
    mode: OutputMode,
) -> anyhow::Result<()> {
    use rekindle_types::display::{Check, StatusSnapshot};

    let value = helpers::send(
        client,
        IpcRequest::from(rekindle_ipc::protocol::node::Status),
    )
    .await?;

    if mode.is_structured() {
        return format::print_structured(&value, mode);
    }

    let snapshot: StatusSnapshot =
        serde_json::from_value(value).map_err(|e| anyhow::anyhow!("status parse failed: {e}"))?;

    if args.doctor.is_some() {
        // Expanded: compact status + full diagnostic checks
        print_status_compact(&snapshot, mode)?;
        format::print_text("")?;
        format::print_kv(
            &[
                ("Service build", snapshot.build.to_string()),
                (
                    "CLI build",
                    rekindle_ipc::build_identity::current(rekindle_ipc::message::BUILD_ID)
                        .to_string(),
                ),
            ],
            mode,
        )?;

        // Append CLI-side local checks
        let mut checks = snapshot.checks;
        let storage_info = helpers::storage_dir(None).map_or("unknown".into(), |p| {
            let size = dir_size(&p);
            format!(
                "{} ({})",
                p.display(),
                rekindle_client::fmt::format_bytes(size)
            )
        });
        checks.push(Check::pass("local.storage", "local", storage_info));
        checks.push(Check::pass(
            "local.cli_version",
            "local",
            env!("CARGO_PKG_VERSION"),
        ));

        // Filter by category if specified
        let category_filter = args.doctor.as_deref().filter(|c| *c != "all");
        let filtered: Vec<Check> = if let Some(cat) = category_filter {
            checks.into_iter().filter(|c| c.category == cat).collect()
        } else {
            checks
        };

        format::print_doctor_checks(&filtered, client.now_ms(), mode)?;

        if args.exit_code {
            use rekindle_types::display::CheckStatus;
            let has_fail = filtered.iter().any(|c| c.status == CheckStatus::Fail);
            let has_warn = filtered.iter().any(|c| c.status == CheckStatus::Warn);
            let code = if has_fail { 2 } else { i32::from(has_warn) };
            std::process::exit(code);
        }
    } else {
        // Compact status only
        print_status_compact(&snapshot, mode)?;
    }

    Ok(())
}

/// Render compact status as key-value pairs.
fn print_status_compact(
    snapshot: &rekindle_types::display::StatusSnapshot,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let route = if snapshot.route_allocated {
        format!("allocated ({}s)", snapshot.route_age_secs.unwrap_or(0))
    } else {
        "none".into()
    };

    let pairs = vec![
        ("State", snapshot.state.clone()),
        (
            "Identity",
            if snapshot.has_identity {
                snapshot
                    .identity_display_name
                    .clone()
                    .unwrap_or_else(|| "initialized".into())
            } else {
                "not initialized".into()
            },
        ),
        ("Attachment", snapshot.attachment.clone()),
        (
            "Public Internet",
            snapshot.public_internet_ready.to_string(),
        ),
        ("Peers", snapshot.peer_count.to_string()),
        ("Route", route),
        (
            "Uptime",
            rekindle_client::fmt::format_uptime(snapshot.uptime_secs),
        ),
        ("Communities", snapshot.community_count.to_string()),
        (
            "Gossip Meshes",
            format!(
                "{} ({} peers)",
                snapshot.gossip_meshes, snapshot.gossip_mesh_peers
            ),
        ),
    ];
    format::print_kv(&pairs, mode)
}

/// Show status when the daemon is unreachable. Shows only local state.
pub fn cmd_status_offline(mode: OutputMode) -> anyhow::Result<()> {
    let storage_info = helpers::storage_dir(None).map_or("unknown".into(), |p| {
        let size = dir_size(&p);
        format!(
            "{} ({})",
            p.display(),
            rekindle_client::fmt::format_bytes(size)
        )
    });
    let registry_exists = helpers::registry_path().is_ok_and(|p| p.exists());

    if mode.is_structured() {
        let value = serde_json::json!({
            "daemon": "not running",
            "identities_exist": registry_exists,
            "storage": storage_info,
            "build": rekindle_ipc::build_identity::current(rekindle_ipc::message::BUILD_ID),
        });
        return format::print_structured(&value, mode);
    }

    let pairs = vec![
        ("Daemon", "not running".to_string()),
        (
            "Identities",
            if registry_exists {
                "exists".into()
            } else {
                concat!("not found — run: ", crate::error::cmd!("init")).into()
            },
        ),
        ("Storage", storage_info),
    ];
    format::print_kv(&pairs, mode)?;
    format::print_text(concat!(
        "\n  start the daemon: ",
        crate::error::cmd!("node start")
    ))
}

pub async fn dispatch(
    cmd: &NetworkCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    match cmd {
        NetworkCmd::Peers => {
            let value = helpers::send(client, IpcRequest::from(host::NetworkPeers)).await?;
            if mode.is_structured() {
                return format::print_structured(&value, mode);
            }
            let peers = value.as_array().map_or_default(|arr| {
                arr.iter()
                    .map(|p| {
                        vec![
                            p.get("key_short")
                                .and_then(|v| v.as_str())
                                .unwrap_or("?")
                                .to_string(),
                            p.get("has_route")
                                .and_then(serde_json::Value::as_bool)
                                .map_or("?".into(), |b| if b { "yes".into() } else { "no".into() }),
                            p.get("failure_count")
                                .and_then(serde_json::Value::as_u64)
                                .map_or("0".into(), |n| n.to_string()),
                            p.get("circuit_open")
                                .and_then(serde_json::Value::as_bool)
                                .map_or("no".into(), |b| {
                                    if b {
                                        "OPEN".into()
                                    } else {
                                        "closed".into()
                                    }
                                }),
                        ]
                    })
                    .collect::<Vec<_>>()
            });
            table::print_table(&["Peer", "Route", "Failures", "Circuit"], &peers, mode)
        }
        NetworkCmd::Status => {
            let value = helpers::send(client, IpcRequest::from(host::NetworkStatus)).await?;
            format::print_structured(&value, mode)
        }
    }
}
