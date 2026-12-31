use rekindle_workspace::layout::Side;

use super::super::caps::Env;
use super::{tmux_move, tmux_pane};

#[test]
fn a_move_goes_on_in_tmux_only_from_an_inner_pane_that_is_not_zoomed() {
    for (side, flag, edge) in [
        (Side::Left, "-L", "left"),
        (Side::Down, "-D", "bottom"),
        (Side::Up, "-U", "top"),
        (Side::Right, "-R", "right"),
    ] {
        let told = tmux_move("%3", side);
        assert_eq!(
            told[4],
            format!("#{{||:#{{window_zoomed_flag}},#{{pane_at_{edge}}}}}")
        );
        assert_eq!(told[6], format!("select-pane -t %3 {flag}"));
    }
}

#[test]
fn the_pane_is_named_only_inside_tmux() {
    let env = |vars: &[(&str, &str)]| Env {
        terminal: true,
        vars: vars
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    };
    assert_eq!(
        tmux_pane(&env(&[
            ("TMUX", "/tmp/tmux-1000/default,1,0"),
            ("TMUX_PANE", "%3")
        ])),
        Some("%3".to_owned())
    );
    assert_eq!(tmux_pane(&env(&[("TMUX_PANE", "%3")])), None);
    assert_eq!(tmux_pane(&env(&[("TMUX", "x")])), None);
}
