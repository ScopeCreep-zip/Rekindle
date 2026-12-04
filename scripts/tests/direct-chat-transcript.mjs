import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

test("direct chat lets the Host move its status row outside the authored transcript", () => {
  const chat = readFileSync(
    new URL("../../src/windows/chat_window/DirectChat.tsx", import.meta.url),
    "utf8"
  );
  assert.match(
    chat,
    /<SlotMount slot="chatArea">\s*<SlotMount slot="directChatToolbar">\s*<div class="chat-peer-status">/
  );
  assert.match(chat, /<\/SlotMount>[\s\S]*<MessageList/);
});
