import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const group = readFileSync(
  new URL("../../src/windows/chat_window/GroupChat.tsx", import.meta.url),
  "utf8"
);
const tree = readFileSync(new URL("../../src/styles/skin-tree.css", import.meta.url), "utf8");
const lobby = readFileSync(
  new URL("../../src/components/chat/GameLobbyCard.tsx", import.meta.url),
  "utf8"
);

test("Leave and the idle lobby share the group action strip", () => {
  const header = group.slice(
    group.indexOf('<div class="group-chat-header">'),
    group.indexOf("<MessageList")
  );
  assert.match(
    header,
    /group-chat-leave[\s\S]*<GameLobbyCard[^>]*\/>\s*<\/Show>\s*<\/div>\s*<\/div>/
  );
  assert.doesNotMatch(
    tree,
    /\.skin-slot-mount:has\(> \.group-chat-header\)\s*\{[^}]*grid-template-columns:[^;]*auto/
  );
});

test("group action hit targets keep their size when the strip wraps", () => {
  const css = readFileSync(
    new URL("../../src/styles/theme/17-group-dm.css", import.meta.url),
    "utf8"
  );
  assert.match(
    css,
    /\.group-chat-header\s+button\s*\{[^}]*flex:\s*none;[^}]*min-block-size:\s*24px;/
  );
});

test("compact group chat mounts the same lobby below the header and above the transcript", () => {
  assert.match(
    group,
    /<GameLobbyCard[^>]*compactRow=\{compactLobbyRow\}[^>]*\/>\s*<\/Show>\s*<\/div>\s*<\/div>\s*<div data-chat-row="game-lobby" ref=\{setLobbyRow\} \/>[\s\S]*<MessageList/
  );
  assert.equal([...group.matchAll(/<GameLobbyCard\b/g)].length, 1);
  assert.match(lobby, /<Portal mount=\{row\(\)\}>\{card\}<\/Portal>/);
  assert.match(lobby, /<Show when=\{props\.compactRow\(\)\} fallback=\{card\}>/);
});

test("authored and compact chat both budget space for the group strip", () => {
  const authored = readFileSync(
    new URL("../../crates/rekindle-skin/src/shape/sizing.rs", import.meta.url),
    "utf8"
  );
  const reflow = readFileSync(
    new URL("../../crates/rekindle-skin/src/skin_tree/reflow_rows.rs", import.meta.url),
    "utf8"
  );
  assert.match(authored, /chat_strip::height\(/, "authored chat still budgets a single 28px row");
  assert.match(reflow, /chat_strip::height\(/, "compact chat does not budget the same strip");
});
