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
    if (context.parentURL?.split("?")[0] === module.href && /^\.\.?\//.test(specifier)) {
      return { url: new URL(`${specifier}.ts`, module).href, shortCircuit: true };
    }
    return next(specifier, context);
  },
});
const { initialFire, keepPlace, keptPlace, placeKey, restoredTreeState } = await import(
  module.href
);
const { applyTreeOp, initialTreeState, runTriggers } = await import(
  new URL("./signalEffects.ts", module).href
);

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
  keepPlace("alloy:main:", {
    nodes: { Tab: { state: "selected" } },
    view: "communities",
    pages: { 1: 3 },
  });
  // The reflowed root mounts: it starts where the authored one stood.
  const reflowed = restoredTreeState(keptPlace("alloy:main:"), alloy);
  assert.equal(reflowed.view, "communities");
  assert.deepEqual(reflowed.pages, { 1: 3 });
  // Node effects are derived again by the pack's triggers, not carried.
  assert.deepEqual(reflowed.nodes, {});
  // And back: a flip to authored after a move to Servers keeps that.
  keepPlace("alloy:main:", { ...reflowed, view: "servers", pages: { 1: 1 } });
  const authored = restoredTreeState(keptPlace("alloy:main:"), alloy);
  assert.equal(authored.view, "servers");
  assert.deepEqual(authored.pages, { 1: 1 });
});

test("a tree without the kept view or page starts on its defaults for them", () => {
  // Another pack with only Friends and Servers, group 1 of two pages.
  const smaller = [{ ...alloy[0], children: alloy[0].children.slice(0, 2) }];
  const state = restoredTreeState({ view: "communities", pages: { 1: 3, 2: 0 } }, smaller);
  assert.equal(state.view, "friends");
  assert.deepEqual(state.pages, { 1: 0 });
});

test("a window with nothing kept starts on Friends, on Friends' page", () => {
  assert.deepEqual(restoredTreeState(undefined, alloy), {
    nodes: {},
    pages: { 1: 0 },
    view: "friends",
  });
  assert.equal(keptPlace("combat:main:"), undefined);
});

// Combat's buddy list (golden combat.txt): its views in MainTabbedArea, and a
// second container of the same group (its button areas) with more pages.
const combat = [
  {
    id: "MainTabbedArea",
    role: { kind: "views" },
    controlGroup: 1,
    triggers: [],
    children: [
      view("BuddyView", "friends"),
      view("ServerView", "servers"),
      view("DownloadView", "files"),
      view("MainTabbedArea.Communities", "communities"),
    ],
  },
  {
    id: "ButtonArea",
    role: { kind: "buttonBar" },
    controlGroup: 1,
    triggers: [],
    children: ["F", "S", "D", "C", "X"].map((id) => ({
      id,
      role: { kind: "button" },
      triggers: [],
    })),
  },
];

test("a page left from another view never hides every view", () => {
  // Kept from a pack where Servers was shown while group 1 stood on page 3:
  // restored as given, Servers was off its page and page 3's view off its
  // view, and Combat drew a blank content area (Linux on fd8a0ac4f).
  const state = restoredTreeState({ view: "servers", pages: { 1: 3 } }, combat);
  assert.equal(state.view, "servers");
  assert.equal(state.pages[1], 1);
});

test("a page every container of its group does not have is dropped", () => {
  // Page 4 is in the button area only: MainTabbedArea has four pages.
  const state = restoredTreeState({ view: "files", pages: { 1: 4, 7: 0 } }, combat);
  assert.deepEqual(state.pages, { 1: 2 });
});

test("switching packs restores nothing of the previous pack", () => {
  // The place is keyed by the shown skin (SkinTreeWindow): Combat's key holds
  // nothing when only another pack's was kept, so it opens on Friends.
  keepPlace("alloy:main:", { nodes: {}, view: "communities", pages: { 1: 3 } });
  const state = restoredTreeState(keptPlace("combat:main:"), combat);
  assert.deepEqual(state, { nodes: {}, pages: { 1: 0 }, view: "friends" });
});

test("every pack opens with its shown view on a valid page", () => {
  for (const tree of [alloy, combat]) {
    for (const kept of [
      undefined,
      { view: "communities", pages: { 1: 9 } },
      { view: "videos", pages: {} },
    ]) {
      const state = restoredTreeState(kept, tree);
      const views = tree[0].children;
      const page = state.pages[1] ?? 0;
      assert.ok(page < views.length, `page ${page} of ${views.length}`);
      assert.equal(views[page].role.key, state.view, `${tree[0].id}: ${JSON.stringify(kept)}`);
    }
  }
});

test("a resumed root's first fire never moves its view, a fresh root's does", () => {
  // Alloy's buddy list on a remount with no flip (Linux on 027ecfeaa -x11):
  // a trigger on a signal already true at mount paged the restored tree back.
  const fired = [
    { node: "TabbedControl", run: { kind: "groupPage", arg: { group: 1, page: 0 } } },
    { node: "Tab", run: { kind: "showView", arg: "friends" } },
    { node: "Lamp", run: { kind: "setState", arg: "on" } },
  ];
  assert.deepEqual(
    initialFire(fired, true).map((f) => f.node),
    ["Lamp"]
  );
  assert.deepEqual(initialFire(fired, false), fired);
});

test("a view switched by a skin action is kept and restored on a remount", () => {
  // Alloy's Communities tab pages group 1 to its Communities view; the tree
  // keeps that place on every change, and a remount starts there.
  const state = initialTreeState();
  assert.ok(
    applyTreeOp(
      state,
      "TabDownloadButton.Communities",
      { kind: "groupPage", arg: { group: 1, page: 3 } },
      alloy
    )
  );
  assert.equal(state.view, "communities");
  keepPlace("alloy:main:", state);
  const remounted = restoredTreeState(keptPlace("alloy:main:"), alloy);
  assert.equal(remounted.view, "communities");
  assert.equal(remounted.pages[1], 3);
  // The same by a showView action.
  assert.ok(applyTreeOp(state, "Tab", { kind: "showView", arg: "servers" }, alloy));
  keepPlace("alloy:main:", state);
  const again = restoredTreeState(keptPlace("alloy:main:"), alloy);
  assert.equal(again.view, "servers");
  assert.equal(again.pages[1], 1);
});

test("Alloy's served Communities tab shows Communities through the store, kept and restored", () => {
  // TabDownloadButton.Communities as rekindle-skin serves it (Main): on
  // LeftDown, ShowView(Communities) then GroupPage { group: 1, page: 3 };
  // the Communities view showsWith Communities under group 1's TabbedControl.
  const served = [
    { kind: "showView", arg: "communities" },
    { kind: "groupPage", arg: { group: 1, page: 3 } },
  ];
  const state = initialTreeState();
  for (const run of served)
    assert.ok(applyTreeOp(state, "TabDownloadButton.Communities", run, alloy));
  assert.deepEqual(
    { view: state.view, pages: state.pages },
    { view: "communities", pages: { 1: 3 } }
  );
  keepPlace("builtin:alloy:main:", state);
  const remounted = restoredTreeState(keptPlace("builtin:alloy:main:"), alloy);
  assert.deepEqual(
    { view: remounted.view, pages: remounted.pages },
    { view: "communities", pages: { 1: 3 } }
  );
});

test("a pack switch while a non-default view shows starts the new pack from its own default", () => {
  // Symbiosis left on Communities; the buddy list then lays Alloy. The new
  // pack's tree starts on its own default, and what it shows and its store
  // agree (Friends on Friends' page); a return to Symbiosis starts fresh too.
  const symbiosis = placeKey("builtin:symbiosis", "main", undefined);
  const alloyKey = placeKey("builtin:alloy", "main", undefined);
  keepPlace(symbiosis, { nodes: {}, view: "communities", pages: { 1: 3 } });
  const opened = restoredTreeState(keptPlace(alloyKey), alloy);
  assert.deepEqual(
    { view: opened.view, pages: opened.pages },
    { view: "friends", pages: { 1: 0 } }
  );
  keepPlace(alloyKey, opened);
  assert.equal(keptPlace(symbiosis), undefined);
  // A remount of Alloy keeps where Alloy stood, store and view agreeing.
  keepPlace(alloyKey, { nodes: {}, view: "servers", pages: { 1: 1 } });
  const remounted = restoredTreeState(keptPlace(alloyKey), alloy);
  assert.deepEqual(
    { view: remounted.view, pages: remounted.pages },
    { view: "servers", pages: { 1: 1 } }
  );
});

// Defect 130: a trigger batch that moved the view recorded the new view as
// already seen, so the pack's own Show triggers for it never ran, and the
// old tab's selected art stood over the new page (Communities selected
// over Friends after a skin switch, Mac and Linux reflow-fit). A pack whose
// tabs draw their selected art on Show(view), and whose trigger on a signal
// already true at mount pages to Communities.
const show = (view, state) => ({
  on: { kind: "show", arg: view },
  run: { kind: "setState", arg: state },
});
const tabbed = [
  {
    id: "FriendsTab",
    role: { kind: "button" },
    triggers: [show("friends", "down"), show("communities", "normal")],
  },
  {
    id: "CommunitiesTab",
    role: { kind: "button" },
    triggers: [show("communities", "down"), show("friends", "normal")],
  },
  {
    id: "Pager",
    role: { kind: "decor" },
    triggers: [{ on: { kind: "activate" }, run: { kind: "showView", arg: "communities" } }],
  },
  ...alloy,
];
const signals = {
  focused: true,
  can: [],
  cannot: [],
  userTyping: false,
  voiceRinging: false,
  talking: false,
  disconnected: false,
  newNotification: false,
  disabledReasons: {},
};
const selected = (state) =>
  ["FriendsTab", "CommunitiesTab"].filter((id) => state.nodes[id]?.state === "down");
const replay = (state, before, first) =>
  runTriggers(
    tabbed,
    before,
    signals,
    () => state.view,
    (f) => applyTreeOp(state, f.node, f.run, tabbed, f.cause),
    first
  );

test("a trigger batch that shows another view runs that view's own Show triggers", () => {
  const state = initialTreeState();
  const before = replay(state, null);
  assert.equal(state.view, "communities");
  assert.deepEqual(selected(state), ["CommunitiesTab"]);
  assert.equal(before.view, "communities");
  // A press back to Friends: the art follows the page again.
  applyTreeOp(state, "FriendsTab", { kind: "showView", arg: "friends" }, tabbed);
  replay(state, before);
  assert.equal(state.view, "friends");
  assert.deepEqual(selected(state), ["FriendsTab"]);
});

test("a resumed root keeps its view and draws that view's tab selected", () => {
  // Restored on Friends: its first pass skips the pager (initialFire), and
  // the art is the restored view's, before and after a re-press.
  const state = restoredTreeState({ nodes: {}, view: "friends", pages: { 1: 0 } }, tabbed);
  const before = replay(state, null, (f) => initialFire(f, true));
  assert.equal(state.view, "friends");
  assert.deepEqual(selected(state), ["FriendsTab"]);
  applyTreeOp(state, "CommunitiesTab", { kind: "showView", arg: "communities" }, tabbed);
  replay(state, before);
  assert.deepEqual([state.view, selected(state)], ["communities", ["CommunitiesTab"]]);
});

test("a pack whose Show triggers cycle stops at the pass limit and says so", () => {
  const cycling = [
    {
      id: "Pager",
      role: { kind: "decor" },
      triggers: [
        { on: { kind: "show", arg: "friends" }, run: { kind: "showView", arg: "communities" } },
        { on: { kind: "show", arg: "communities" }, run: { kind: "showView", arg: "friends" } },
      ],
    },
    ...alloy,
  ];
  const state = initialTreeState();
  const ran = runTriggers(
    cycling,
    null,
    signals,
    () => state.view,
    (f) => applyTreeOp(state, f.node, f.run, cycling, f.cause)
  );
  assert.equal(ran.settled, false);
  const settled = replay(initialTreeState(), null);
  assert.equal(settled.settled, true);
});

// A signal held on (notificationsVisited: no new notification) whose trigger
// shows Friends fires on its edge only: a pass a view press starts never
// fires it again, fresh or resumed (reflow-fit's tab press, 2026-12-12).
const held = [
  {
    id: "FriendsTab",
    role: { kind: "button" },
    triggers: [
      {
        on: { kind: "app", arg: { kind: "notificationsVisited" } },
        run: { kind: "showView", arg: "friends" },
      },
      show("friends", "down"),
      show("communities", "normal"),
    ],
  },
  ...tabbed.slice(1).filter((n) => n.id !== "Pager"),
];
const pressHolds = (state, before) => {
  applyTreeOp(state, "CommunitiesTab", { kind: "showView", arg: "communities" }, held);
  return runTriggers(
    held,
    before,
    signals,
    () => state.view,
    (f) => applyTreeOp(state, f.node, f.run, held, f.cause)
  );
};

test("a view press never re-fires a signal trigger held on", () => {
  const state = initialTreeState();
  const before = runTriggers(
    held,
    null,
    signals,
    () => state.view,
    (f) => applyTreeOp(state, f.node, f.run, held, f.cause)
  );
  assert.equal(state.view, "friends");
  pressHolds(state, before);
  assert.equal(state.view, "communities");
});

test("a resumed root's view press never re-fires a signal trigger held on", () => {
  const state = restoredTreeState({ nodes: {}, view: "friends", pages: {} }, held);
  const before = runTriggers(
    held,
    null,
    signals,
    () => state.view,
    (f) => applyTreeOp(state, f.node, f.run, held, f.cause),
    (f) => initialFire(f, true)
  );
  pressHolds(state, before);
  assert.equal(state.view, "communities");
});
