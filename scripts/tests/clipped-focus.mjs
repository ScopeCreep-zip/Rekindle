import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

test("controls in conversation chrome and community rails have room for the focus indicator", () => {
  const css = readFileSync(
    new URL("../../src/styles/theme/00-focus.css", import.meta.url),
    "utf8"
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const inset = [...css.matchAll(/([^{}]+)\{[^{}]*outline-offset:\s*-3px;/g)]
    .map((rule) => rule[1])
    .join("\n");
  for (const role of [
    ".chat-peer-status",
    ".group-chat-header",
    ".game-lobby",
    ".message-input-shell",
    ".community-header-actions",
    ".member-item",
    // Linux #83: the selected channel's ring was cut to 161x171 of 161x186
    // by the sidebar's scroller when a long name wrapped.
    ".channel-item",
    ".community-item",
  ]) {
    assert.ok(inset.includes(role), `${role} lacks an inset focus ring`);
  }
});
