// Run with node --experimental-transform-types --test scripts/tests/tree-memory.mjs.
// ADR 0024 §2: a skin window's view and control-group pages survive a new
// tree root (a flip between authored and reflowed, or a mount for a
// re-served shell). Alloy's buddy list showed Communities, then Friends
// 0.5 s after a community create, when its layout flipped and the new root
// started on the default view (Linux skc23, both displays).
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

const module = new URL("../../src/components/skin-tree/tree_memory.ts", import.meta.url);
// The app's bundler resolves extensionless imports; node needs the file.
registerHooks({
  resolve(specifier, context, next) {
    if (context.parentURL?.split("?")[0] === module.href && specifier === "./signalEffects") {
      return { url: new URL("./signalEffects.ts", module).href, shortCircuit: true };
    }
    return next(specifier, context);
  },
});
const { keepPlace, keptPlace, restoredTreeState } = await import(module.href);

const view = (id, key) => ({ id, role: { kind: "view", key }, triggers: [] });
// Alloy's TabbedControl (control group 1): Friends, Servers, Files, Communities.
const alloy = [
  {
    id: "TabbedControl",
    role: { kind: "views" },
    controlGroup: 1,
    triggers: [],
    children: [
      view("BuddyView", "friends"),
      view("ServerView", "servers"),
      view("DownloadView", "files"),
      view("TabbedControl.Communities", "communities"),
    ],
  },
];

test("a flip mid-view keeps the shown view and its page", () => {
  // The authored root showed Communities (page 3 of group 1).
  keepPlace("main", { nodes: { Tab: { state: "selected" } }, view: "communities", pages: { 1: 3 } });
  // The reflowed root mounts: it starts where the authored one stood.
  const reflowed = restoredTreeState(keptPlace("main"), alloy);
  assert.equal(reflowed.view, "communities");
  assert.deepEqual(reflowed.pages, { 1: 3 });
  // Node effects are derived again by the pack's triggers, not carried.
  assert.deepEqual(reflowed.nodes, {});
  // And back: a flip to authored after a move to Servers keeps that.
  keepPlace("main", { ...reflowed, view: "servers", pages: { 1: 1 } });
  const authored = restoredTreeState(keptPlace("main"), alloy);
  assert.equal(authored.view, "servers");
  assert.deepEqual(authored.pages, { 1: 1 });
});

test("a tree without the kept view or page starts on its defaults for them", () => {
  // Another pack with only Friends and Servers, group 1 of two pages.
  const smaller = [{ ...alloy[0], children: alloy[0].children.slice(0, 2) }];
  const state = restoredTreeState({ view: "communities", pages: { 1: 3, 2: 0 } }, smaller);
  assert.equal(state.view, "friends");
  assert.deepEqual(state.pages, {});
});

test("a window with nothing kept starts on the default view", () => {
  assert.deepEqual(restoredTreeState(undefined, alloy), { nodes: {}, pages: {}, view: "friends" });
  assert.equal(keptPlace("chat"), undefined);
});
