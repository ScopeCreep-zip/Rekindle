// Run with node --experimental-transform-types --test scripts/tests/skin-selected.mjs.
// T11/T13: only the tab of the tree's shown view is marked selected (the
// Host's `[data-selected]` rule draws its Selected/Down art, its glyph its
// selected face), and the Communities glyph and labels draw only the faces
// the Host measured from the copied art (item 12c), never a colour of their
// own, `currentColor` or a theme token.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const { selectedTab } = await import(
  new URL("../../src/components/skin-tree/nodeQueries.ts", import.meta.url).href
);
const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");

const tab = (id, key) => ({ id, role: { kind: "tab", key } });
// Symbiosis's strip with its Communities clone, and a view and a button of the same key.
const strip = [
  tab("ButtonFriendsTab", "friends"),
  tab("ButtonServersTab", "servers"),
  tab("ButtonVideosTab", "videos"),
  tab("ButtonVideosTab.Communities", "communities"),
  { id: "XfireView.Communities", role: { kind: "view", key: "communities" } },
  { id: "CommunitiesOpen", role: { kind: "button" } },
];

test("only the shown view's tab is selected", () => {
  for (const view of ["friends", "servers", "videos", "communities"]) {
    const chosen = strip.filter((n) => selectedTab(n, view)).map((n) => n.id);
    assert.equal(chosen.length, 1, `${view}: ${chosen}`);
    assert.equal(strip.find((n) => n.id === chosen[0]).role.key, view);
  }
  // Friends shown: the Communities clone is not selected (T13).
  assert.equal(selectedTab(strip[3], "friends"), false);
});

test("the Communities glyph and faces carry no colour of their own", () => {
  const glyph = read("src/components/skin-tree/communities-glyph.json");
  assert.doesNotMatch(glyph, /#|rgb|currentcolor/i);
  const view = read("src/components/skin-tree/NodeLabelView.tsx");
  const drawing = view.slice(
    view.indexOf("const CommunitiesGlyph"),
    view.indexOf("const NODE_GLYPHS")
  );
  assert.doesNotMatch(drawing, /currentColor|fill="|#[0-9a-f]{3,6}/i);
  const sheet = read("src/styles/skin-tree.css");
  for (const cls of ["rk-glyph-ink", "rk-glyph-shade"]) {
    const rule = sheet.slice(sheet.indexOf(`.${cls} {`)).split("}")[0];
    assert.match(rule, /fill: var\(--face-(ink|shade)\);/, cls);
  }
  const faces = sheet.slice(
    sheet.indexOf(".skin-node-label[data-faces] {"),
    sheet.indexOf("[data-span]")
  );
  assert.doesNotMatch(faces, /--color-xfire|currentcolor/i);
  for (const state of ["normal", "hover", "down", "disabled", "selected"]) {
    assert.match(faces, new RegExp(`--face-ground-${state}`), state);
  }
});
