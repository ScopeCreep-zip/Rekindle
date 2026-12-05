import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

test("the chat toolbar has named glyph actions and uses the pack text colour", () => {
  const chat = readFileSync(
    new URL("../../src/windows/chat_window/DirectChat.tsx", import.meta.url),
    "utf8"
  );
  const css = readFileSync(
    new URL("../../src/styles/theme/06-member-profile-popup.css", import.meta.url),
    "utf8"
  );
  assert.match(chat, /aria-label=\{`Start voice call with/);
  assert.match(chat, /aria-label=\{`Start video call with/);
  for (const glyph of ["phone", "video", "hangup", "shield", "gamepad"]) {
    assert.ok(chat.includes(`<SkinGlyph name="${glyph}"`), `missing ${glyph} glyph`);
  }
  assert.match(css, /\.chat-call-btn\s*\{[^}]*color:\s*var\(--color-xfire-text-dim\)/);
});
