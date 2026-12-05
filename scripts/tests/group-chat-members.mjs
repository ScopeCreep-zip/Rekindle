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

test("every group member has a single ellipsized cell and the roster title lists all names", () => {
  assert.match(group, /<ul\b[^>]*class="group-chat-members"[^>]*title=\{memberList\(\)\}/);
  assert.match(
    group,
    /<For each=\{members\(\)\}>\{\(m\) => <li class="group-chat-member">\{m.label\}<\/li>\}/
  );
  const roster = styles.match(/\.group-chat-members \{([^}]+)\}/)?.[1];
  assert.match(roster, /display: grid/);
  const label = styles.match(/\.group-chat-member \{([^}]+)\}/)?.[1];
  assert.match(label, /display: block/);
  assert.match(label, /white-space: nowrap/);
  assert.match(label, /text-overflow: ellipsis/);
  assert.doesNotMatch(label, /min-width: [1-9]/);
});
