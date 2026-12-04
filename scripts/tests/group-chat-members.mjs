import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const group = readFileSync(
  new URL("../../src/windows/chat_window/GroupChat.tsx", import.meta.url),
  "utf8"
);
const styles = readFileSync(
  new URL("../../src/styles/theme/17-group-dm.css", import.meta.url),
  "utf8"
);

test("the group member area paints one ellipsized line with the complete roster as its title", () => {
  assert.match(group, /class="group-chat-members"\s+title=\{memberList\(\)\}/);
  assert.match(group, /class="group-chat-member"[^>]*>\{memberList\(\)\}/);
  const label = styles.match(/\.group-chat-member \{([^}]+)\}/)?.[1];
  assert.match(label, /display: block/);
  assert.match(label, /white-space: nowrap/);
  assert.match(label, /text-overflow: ellipsis/);
  assert.doesNotMatch(label, /min-width: [1-9]/);
});
