//! Geometry shared by the authored aperture check and the compact chat flow.

use std::fmt::Write as _;

use rekindle_types::group_dm::MAX_MEMBERS;

const PAD_X: i32 = 8;
const PAD_Y: i32 = 4;
const GAP_X: i32 = 8;
const GAP_Y: i32 = 4;
const MEMBER_WIDTH: i32 = 62;
const MEMBER_GAP: i32 = 4;
const MEMBER_LINE: i32 = 14;
const ACTION_LINE: i32 = 24;
const LOBBY_WIDTH: i32 = 112;
const LOBBY_ROW: &str = r#"[data-chat-row="game-lobby"]"#;

/// The lobby shares the authored action strip and has a row in reflow.
#[derive(Clone, Copy)]
pub(crate) enum Layout {
    Authored,
    Reflowed,
}

// Timer, Rename (or its input), Call, Invite, Leave and Host a game lobby.
const ACTIONS: [(&str, i32); 6] = [
    (".chat-disappearing", 76),
    (".group-chat-rename-control", 84),
    (".group-chat-call", 72),
    (".group-chat-invite", 54),
    (".group-chat-leave", 44),
    (
        ".game-lobby:not(:has(.game-lobby-title, .game-lobby-error))",
        LOBBY_WIDTH,
    ),
];

fn items(width: i32, layout: Layout) -> impl Iterator<Item = (i32, i32, i32)> {
    let room = (width - 2 * PAD_X).max(1);
    let per_line = ((room + MEMBER_GAP) / (MEMBER_WIDTH + MEMBER_GAP)).max(1);
    let mut y = PAD_Y
        + i32::try_from(MAX_MEMBERS.div_ceil(usize::try_from(per_line).unwrap())).unwrap()
            * MEMBER_LINE
        + GAP_Y;
    let mut x = 0;
    ACTIONS.into_iter().enumerate().map(move |(i, (_, w))| {
        let w = room.min(w);
        let separate_lobby = matches!(layout, Layout::Reflowed) && i == ACTIONS.len() - 1;
        if separate_lobby {
            x = 0;
            y += ACTION_LINE + PAD_Y;
        } else if x != 0 && x + w > room {
            x = 0;
            y += ACTION_LINE + GAP_Y;
        }
        let item = (PAD_X + x, y, w);
        x += w + GAP_X;
        item
    })
}

/// The height required by the group chat controls for a full roster and
/// the idle lobby. An active lobby takes its natural height in the scroller.
pub(crate) fn height(width: i32, layout: Layout) -> i32 {
    items(width, layout).last().unwrap().1 + ACTION_LINE + PAD_Y
}

/// Emit the same item sizes that the Host uses in its geometry checks.
pub(crate) fn css(out: &mut String) {
    out.push_str("@layer shape {\n");
    writeln!(
        out,
        ".group-chat-header {{ padding: {PAD_Y}px {PAD_X}px; gap: {GAP_Y}px {GAP_X}px; }}"
    )
    .unwrap();
    writeln!(
        out,
        ".group-chat-members {{ grid-template-columns: repeat(auto-fit, minmax(min(100%, {MEMBER_WIDTH}px), 1fr)); column-gap: {MEMBER_GAP}px; line-height: {MEMBER_LINE}px; }}"
    )
    .unwrap();
    writeln!(
        out,
        ".group-chat-actions > :is(button, form, div, section) {{ min-block-size: {ACTION_LINE}px; }}"
    )
    .unwrap();
    for (selector, width) in ACTIONS {
        writeln!(
            out,
            ".group-chat-actions > {selector} {{ inline-size: min(100%, {width}px); }}"
        )
        .unwrap();
    }
    writeln!(
        out,
        "{LOBBY_ROW}:not(:has(.game-lobby)) {{ display: none; }}\n\
         .skin-reflow {LOBBY_ROW} {{ flex: none; padding: 0 {PAD_X}px {PAD_Y}px; overflow-wrap: anywhere; }}\n\
         .skin-reflow {LOBBY_ROW} .game-lobby {{ padding: 0; border: 0; }}\n\
         .skin-reflow {LOBBY_ROW} .game-lobby > button {{ align-self: start; inline-size: min(100%, {LOBBY_WIDTH}px); min-block-size: {ACTION_LINE}px; }}"
    )
    .unwrap();
    out.push_str("}\n");
}

#[cfg(test)]
#[path = "chat_strip_tests.rs"]
mod tests;
