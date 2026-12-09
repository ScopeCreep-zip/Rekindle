// Run with node --experimental-transform-types --test scripts/tests/menu-keys.mjs.
// Plan item 14: the menus' keyboard model (WAI-ARIA APG menu pattern) where
// it is ours (`components/menu/menu_keys.ts`), and the tree every menu is
// drawn from (`ipc/commands/dto_skin_menu.ts`): Escape and the arrow back
// close only the cascade with focus and return focus to its item (Kobalte
// closes every menu on Escape); a radio choice closes its menu, a checkbox
// stays open; the served Status radio group is marked with the Host's status; and the renderer gives
// each kind its role, its mark and its cascade.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const keysUrl = new URL("src/components/menu/menu_keys.ts", root);
const dtoUrl = new URL("src/ipc/commands/dto_skin_menu.ts", root);
// The app's bundler resolves extensionless imports; node needs the file
// (both modules import only types, which the transform erases).
registerHooks({
  resolve(specifier, context, next) {
    const parent = context.parentURL?.split("?")[0];
    if ((parent === keysUrl.href || parent === dtoUrl.href) && specifier.startsWith(".")) {
      return { url: new URL(`${specifier}.ts`, parent).href, shortCircuit: true };
    }
    return next(specifier, context);
  },
});
const { cascadeKey, closesOnSelect } = await import(keysUrl.href);
const { bindMenu } = await import(dtoUrl.href);

test("Escape in a cascade closes that cascade only", () => {
  assert.equal(cascadeKey("Escape"), "close");
  assert.equal(cascadeKey("Escape", true), "close");
});

test("the arrow back toward the opener closes the cascade, either direction", () => {
  assert.equal(cascadeKey("ArrowLeft"), "close");
  assert.equal(cascadeKey("ArrowRight"), "pass");
  assert.equal(cascadeKey("ArrowRight", true), "close");
  assert.equal(cascadeKey("ArrowLeft", true), "pass");
});

test("movement, selection and typeahead stay Kobalte's", () => {
  for (const key of ["ArrowUp", "ArrowDown", "Home", "End", "Enter", " ", "a", "Tab"]) {
    assert.equal(cascadeKey(key), "pass", key);
  }
});

test("a radio choice or a command closes its menu; a checkbox stays open", () => {
  assert.equal(closesOnSelect("action"), true);
  assert.equal(closesOnSelect("radioGroup"), true);
  assert.equal(closesOnSelect("checkbox"), false);
});

const live = { selected: { status: "away" }, checked: {}, choices: {} };
const options = ["online", "away", "busy", "invisible"].map((value) => ({
  id: `status.${value}`,
  label: value,
  value,
  run: { kind: "setStatus", arg: value },
}));
const status = { kind: "radioGroup", id: "status", selected: null, options };
const noRefusal = () => undefined;

test("the served Status radio marks the Host's selection and preserves its options", () => {
  const nodes = bindMenu([status], live, noRefusal, noRefusal);
  assert.equal(nodes.length, 1);
  const [group] = nodes;
  assert.equal(group.kind, "radioGroup");
  assert.equal(group.selected, "away");
  assert.deepEqual(
    group.options.map((o) => o.value),
    ["online", "away", "busy", "invisible"]
  );
  assert.equal(new Set(group.options.map((o) => o.id)).size, 4, "stable, distinct ids");
});

test("a live menu keeps its order, separator and destructive mark", () => {
  const served = [
    { kind: "action", id: "file.addFriend", label: "Add Friend…", run: { kind: "addFriend" } },
    { kind: "separator", id: "file.sep" },
    { kind: "action", id: "file.logOff", label: "Log Off", run: { kind: "close" } },
    { kind: "action", id: "file.exit", label: "Exit", run: { kind: "quit" }, danger: true },
  ];
  const nodes = bindMenu(served, live, noRefusal, noRefusal);
  assert.deepEqual(
    nodes.map((n) => n.kind),
    ["action", "separator", "action", "action"]
  );
  assert.equal(nodes[0].id, "file.addFriend");
  assert.equal(nodes[3].danger, true);
});

test("the Host's live values are bound inside its own cascades", () => {
  const served = [{ kind: "submenu", id: "tool.status", label: "Status", items: [status] }];
  const [menu] = bindMenu(served, live, noRefusal, noRefusal);
  assert.equal(menu.items[0].selected, "away");
});

test("the renderer draws each kind with its role, its mark and its cascade", () => {
  const src = readFileSync(new URL("src/components/menu/MenuEntries.tsx", root), "utf8");
  // menuitemcheckbox / menuitemradio with aria-checked come from Kobalte's parts.
  assert.match(src, /<M\.CheckboxItem[\s\S]*?checked=\{props\.node\.checked\}/);
  assert.match(src, /<M\.RadioGroup[\s\S]*?value=\{props\.node\.selected \?\? ""\}/);
  assert.match(src, /<M\.RadioItem/);
  assert.match(src, /<M\.ItemIndicator class=\{`menu-mark menu-mark-\$\{props\.kind\}`\}/);
  assert.match(src, /<M\.Sub open=\{open\(\)\}/);
  assert.match(src, /cascadeKey\(e\.key/);
  assert.match(src, /opener\?\.focus\(/, "focus returns to the cascade's item");
  assert.match(src, /disabled=\{!!props\.node\.refusal\}/, "a refusal disables, never hides");
});
