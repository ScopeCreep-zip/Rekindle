import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");

test("an empty channel explains its empty history and disables bulk selection", () => {
  const list = source("src/components/chat/MessageList.tsx");
  assert.match(list, /props\.messages\.some\(\(message\) => message\.serverMessageId\)/);
  assert.match(list, /disabled=\{selectionDenied\(\) !== null\}/);
  assert.match(list, /aria-disabled=\{selectionDenied\(\) !== null\}/);
  assert.match(list, /props\.channelId && props\.messages\.length === 0[\s\S]*No messages yet/);
});

test("community navigation keeps sections together and can wrap long labels", () => {
  const styles = source("src/styles/theme/14-sidebar-sections-servers-events.css");
  assert.match(styles, /\.community-sidebar \.channel-list \{\s*flex: 0 1 auto/);
  assert.match(
    styles,
    /\.community-sidebar :is\(\.community-name, \.channel-name, \.category-name\) \{[^}]*white-space: normal;[^}]*overflow-wrap: anywhere;/
  );
});
