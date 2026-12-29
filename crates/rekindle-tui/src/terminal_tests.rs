use rekindle_workspace::layout::Side;

use super::{tmux_move, Turned};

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
fn everything_written_on_entering_is_undone_on_leaving() {
    for turned in [
        Turned::AlternateScreen,
        Turned::FocusReports,
        Turned::BracketedPaste,
        Turned::Mouse,
    ] {
        let (mut on, mut off) = (Vec::new(), Vec::new());
        turned.on(&mut on).expect("written");
        turned.off(&mut off).expect("written");
        let mut undone: Vec<String> = modes(&on, 'h');
        undone.sort();
        let mut undoing = modes(&off, 'l');
        undoing.sort();
        assert_eq!(undone, undoing, "{turned:?}");
        assert_ne!(undone, [] as [std::string::String; 0]);
    }
}

/// The private modes that `written` sets with `end`.
fn modes(written: &[u8], end: char) -> Vec<String> {
    String::from_utf8_lossy(written)
        .split("\x1b[?")
        .filter_map(|mode| mode.strip_suffix(end))
        .map(str::to_owned)
        .collect()
}
