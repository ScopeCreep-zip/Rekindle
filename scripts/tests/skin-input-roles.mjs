// Run with node --experimental-transform-types --test scripts/tests/skin-input-roles.mjs.
// Which skin nodes take pointer input themselves (`data-skin-on`): a node
// that does not is `pointer-events: none` (skin-tree.css), and so is all it
// holds unless a rule gives it back. Linux dom48b: Symbiosis's authored
// group chat drew Call and Leave in its ChatArea slot, the slot's part took
// no input, and the press fell through to WindowDraggerTop under it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const { takesInput } = await import(
  new URL("../../src/components/skin-tree/nodeQueries.ts", import.meta.url).href
);

test("the part the shell mounts in a slot takes input; the slot's box passes presses", () => {
  const css = readFileSync(new URL("../../src/styles/skin-tree.css", import.meta.url), "utf8");
  const rule = css.match(
    /\.skin-tree \[data-skin-role\^="slot:"\] > :not\(\[data-skin-node\]\) \{([^}]*)\}/
  );
  assert.ok(rule, "skin-tree.css gives a slot's part pointer input");
  assert.match(rule[1], /pointer-events: auto/);
  for (const key of ["chatArea", "chatEdit", "chatSend", "typingNotice"])
    assert.equal(takesInput({ kind: "slot", key }), false, key);
});

test("the shell's own views and fields take input; art does not", () => {
  for (const kind of ["nameField", "statusText", "statusList", "menuBar", "views", "infoView"])
    assert.equal(takesInput({ kind }), true, kind);
  for (const kind of ["decor", "group", "drag", "logo"])
    assert.equal(takesInput({ kind }), false, kind);
});

test("a typing-notice mount cannot take a pointer press over a pack control", () => {
  const css = readFileSync(new URL("../../src/styles/skin-tree.css", import.meta.url), "utf8");
  assert.match(
    css,
    /\[data-skin-role="slot:typingNotice"\]\s*>\s*\.skin-slot-mount\s*\{[^}]*pointer-events:\s*none/
  );
});

test("authored community frame and tree clip without becoming scroll containers", () => {
  const css = readFileSync(new URL("../../src/styles/skin-tree.css", import.meta.url), "utf8");
  assert.match(
    css,
    /\.app-frame\[data-skin-window="community"\],\s*\.app-frame\[data-skin-window="community"\] > \.skin-tree\s*\{[^}]*overflow:\s*clip/
  );
});

test("a visible toast keeps the root scrollable at the full frame width", () => {
  const css = readFileSync(
    new URL("../../src/styles/theme/08-community-events.css", import.meta.url),
    "utf8"
  );
  const root = css.match(/#root:has\(> \.toast-container \.toast-item\)\s*\{([^}]*)\}/);
  assert.ok(root, "a toast keeps the frame reachable by scrolling");
  assert.match(root[1], /overflow:\s*auto;/);
  assert.match(root[1], /scrollbar-width:\s*none;/);
});
