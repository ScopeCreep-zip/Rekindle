//! A move that goes past our last pane goes on in the multiplexer around
//! us, so one set of keys crosses both.

use std::process::Stdio;

use rekindle_workspace::layout::Side;
use tokio::process::Command;

use super::caps::Env;

/// The tmux pane this client runs in, if it does.
pub fn tmux_pane(env: &Env) -> Option<String> {
    env.var("TMUX")?;
    env.var("TMUX_PANE").map(str::to_owned)
}

/// What tmux is told when a move goes past our last pane: go on that way from
/// the pane we are in, unless it is zoomed or is the last one there itself.
fn tmux_move(pane: &str, side: Side) -> [String; 7] {
    let (flag, edge) = match side {
        Side::Left => ("-L", "left"),
        Side::Down => ("-D", "bottom"),
        Side::Up => ("-U", "top"),
        Side::Right => ("-R", "right"),
    };
    [
        "if-shell".into(),
        "-F".into(),
        "-t".into(),
        pane.into(),
        format!("#{{||:#{{window_zoomed_flag}},#{{pane_at_{edge}}}}}"),
        String::new(),
        format!("select-pane -t {pane} {flag}"),
    ]
}

/// Hand a move to tmux. Whether it moves is its business. The runtime reaps
/// the child.
pub fn hand_over(pane: &str, side: Side) {
    let _ = Command::new("tmux")
        .env_remove("OSC7577_TOKEN")
        .args(tmux_move(pane, side))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(test)]
#[path = "handover_tests.rs"]
mod tests;
