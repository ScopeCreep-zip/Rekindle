// Run with node --experimental-transform-types --test scripts/tests/shown-view.mjs.
// Plan SK2-N4 (12c open (i)): a pack popup with no views of its own
// (StealthX's MainMenuPopup rail, whose tabs page the buddy list's views)
// opened on Friends while the main window showed another view. It shows the
// view its launcher shows, served by the Host (`SkinSignalSet.launcherView`).
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

const module = new URL("../../src/components/skin-tree/shown_view.ts", import.meta.url);
// The app's bundler resolves extensionless imports; node needs the file.
registerHooks({
  resolve(specifier, context, next) {
    if (context.parentURL?.split("?")[0] === module.href && specifier === "./signalEffects") {
      return { url: new URL("./signalEffects.ts", module).href, shortCircuit: true };
    }
    return next(specifier, context);
  },
});
const { shownView, tabPaging, engineViewOf } = await import(module.href);

const page = (p) => [
  { on: { kind: "leftDown" }, run: { kind: "groupPage", arg: { group: 1, page: p } } },
];
const tab = (id, key, p) => ({ id, role: { kind: "tab", key }, triggers: page(p) });
// The rail as StealthX lays it: tabs that page the launcher's group 1, no views.
const rail = [
  {
    id: "MainMenuPopup",
    role: { kind: "part" },
    triggers: [],
    children: [
      tab("TabNormalButton", "friends", 0),
      tab("TabServerButton", "servers", 1),
      tab("TabDownloadButton", "files", 2),
    ],
  },
];
const view = (id, key) => ({ id, role: { kind: "view", key }, triggers: [] });
// A tree that lays its own views (a buddy list, or a popup that serves its own).
const own = [
  {
    id: "TabbedControl",
    role: { kind: "views" },
    controlGroup: 1,
    triggers: [],
    children: [view("BuddyView", "friends"), view("ServerView", "servers")],
  },
];

test("a view-less popup shows its launcher's view", () => {
  assert.equal(shownView(rail, "friends", "servers"), "servers");
  assert.equal(shownView(rail, "friends", "files"), "files");
  // One its tabs do not page too: no tab is then selected, none matching.
  assert.equal(shownView(rail, "friends", "communities"), "communities");
  // The engine's Screenshots is the tree's pictures view.
  assert.equal(shownView(rail, "friends", "screenshots"), "pictures");
});

test("a tree serving its own views keeps its own", () => {
  assert.equal(shownView(own, "friends", "servers"), "friends");
  assert.equal(shownView(own, "servers", "communities"), "servers");
});

test("a launcher view no tree shows falls back to the first served view", () => {
  assert.equal(shownView(rail, "servers", "home"), "friends");
  assert.equal(shownView(rail, "files", "options"), "friends");
});

test("a launched popup always shows a launcher's view, never its own", () => {
  // The Host serves a launched popup its launcher's view from its first
  // signals (Friends until the launcher reports one): the rail drops the
  // view it opened on for it.
  assert.equal(shownView(rail, "servers", "friends"), "friends");
  assert.equal(shownView(rail, "files", "servers"), "servers");
});

test("a followed view shows its tab's page, as a press on the tab would", () => {
  assert.deepEqual(tabPaging(rail, "servers"), {
    node: "TabServerButton",
    run: { kind: "groupPage", arg: { group: 1, page: 1 } },
  });
  assert.equal(tabPaging(rail, "communities"), undefined);
});

test("the launcher reports its view as the engine names it", () => {
  assert.equal(engineViewOf("pictures"), "screenshots");
  assert.equal(engineViewOf("communities"), "communities");
});
