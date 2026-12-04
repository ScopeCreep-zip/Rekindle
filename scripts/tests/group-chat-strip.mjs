import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const group = readFileSync(
  new URL("../../src/windows/chat_window/GroupChat.tsx", import.meta.url),
  "utf8"
);
const tree = readFileSync(new URL("../../src/styles/skin-tree.css", import.meta.url), "utf8");

test("Leave and the idle lobby share the group action strip", () => {
  const header = group.slice(
    group.indexOf('<div class="group-chat-header">'),
    group.indexOf("<MessageList")
  );
  assert.match(header, /group-chat-leave[\s\S]*<GameLobbyCard[^>]*\/>\s*<\/Show>\s*<\/div>/);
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
