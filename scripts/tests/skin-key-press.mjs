// Run with node --experimental-transform-types --test scripts/tests/skin-key-press.mjs.
// A keyboard press (Enter, Space) on a skin control runs what a user's click
// runs, every action in the same order (lead, s54states: Combat's Info switch
// is `groupPage` then `launchPopup`, and a key ran only the first).
import assert from "node:assert/strict";
import { test } from "node:test";

const { keyPressRuns, runsOf } = await import(
  new URL("../../src/components/skin-tree/nodeQueries.ts", import.meta.url).href
);

const none = () => false;
const node = (triggers) => ({ id: "n", role: { kind: "button" }, triggers });
const on = (kind, run) => ({ on: { kind }, run });

/** What a user's click runs: the press down's actions, then the click's (SkinNodeView `fire`). */
const clickRuns = (n, opensItself = none) => [
  ...runsOf(n, "leftDown", opensItself),
  ...runsOf(n, "click", opensItself),
];

test("Combat's Info switch: a key runs groupPage then launchPopup, as a click does", () => {
  const info = node([
    on("click", { kind: "groupPage", arg: { group: 1, page: 2 } }),
    on("click", { kind: "launchPopup", arg: { popup: "InfoPopup" } }),
  ]);
  assert.deepEqual(keyPressRuns(info, none), clickRuns(info));
  assert.deepEqual(
    keyPressRuns(info, none).map((a) => a.kind),
    ["groupPage", "launchPopup"],
  );
});

test("a control on both press down and click: a key runs both, down first", () => {
  const n = node([
    on("click", { kind: "showView", arg: "friends" }),
    on("leftDown", { kind: "groupPage", arg: { group: 0, page: 0 } }),
  ]);
  assert.deepEqual(keyPressRuns(n, none), clickRuns(n));
  assert.deepEqual(
    keyPressRuns(n, none).map((a) => a.kind),
    ["groupPage", "showView"],
  );
});

test("a control pressed only by a double-click: a key runs its double-click actions", () => {
  const n = node([
    on("doubleClick", { kind: "showView", arg: "files" }),
    on("doubleClick", { kind: "launchPopup", arg: { popup: "Files" } }),
  ]);
  assert.deepEqual(
    keyPressRuns(n, none).map((a) => a.kind),
    ["showView", "launchPopup"],
  );
});

test("a key never drags or resizes the window, and leaves a self-opening menu to its menu", () => {
  const n = node([
    on("leftDown", { kind: "dragWindow" }),
    on("click", { kind: "menu", arg: "file" }),
    on("click", { kind: "launchPopup", arg: { popup: "P" } }),
  ]);
  const served = (a) => a.kind === "menu";
  assert.deepEqual(
    keyPressRuns(n, served).map((a) => a.kind),
    ["launchPopup"],
  );
  assert.deepEqual(
    clickRuns(n, served).map((a) => a.kind),
    ["dragWindow", "launchPopup"],
  );
});
