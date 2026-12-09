// Run with node --experimental-transform-types --test scripts/tests/settings-rail.mjs.
// Linux #83 (states, finding 5): at 500x550 Settings' ten tabs wrapped 6+4
// in a top strip, and Profile drew a Save button per field. The tabs stand
// in one vertical category rail beside the panel (Xfire's Options dialog),
// every tab in view with no wrap and no sideways scroller, keyboard-roved
// with the vertical keys (WAI-ARIA tabs, aria-orientation). Profile commits
// its edited fields with one Save; Enter in a field still saves that field.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const src = (p) => readFileSync(new URL(`../../src/${p}`, import.meta.url), "utf8");
const css = (p) => src(`styles/${p}`).replace(/\/\*[\s\S]*?\*\//g, "");

test("Settings' tab rail is vertical and never wraps", () => {
  const win = src("windows/SettingsWindow.tsx");
  assert.match(win, /class="form-tabs settings-rail"/);
  assert.match(win, /aria-orientation="vertical"/);
  assert.match(win, /rovingList\('\[role="tab"\]', \{\s*orientation: "vertical"/);
  assert.match(win, /rovingList\('\[role="tab"\]', \{[^}]*wrap: true/);
  const sheet = css("theme/01-form-primitives.css");
  const rail = /\.form-tabs\.settings-rail\s*\{([^}]*)\}/.exec(sheet)?.[1] ?? "";
  assert.match(rail, /flex-direction\s*:\s*column/);
  assert.match(rail, /flex-wrap\s*:\s*nowrap/);
});

test("Profile has one Save button", () => {
  const tab = src("windows/settings/ProfileTab.tsx");
  assert.equal([...tab.matchAll(/>\s*Save\s*</g)].length, 1);
});

test("Appearance gives the skin list its own bounded scroll area", () => {
  const rules = css("theme/01-settings-appearance.css");
  const list = /\.skin-list\s*\{([^}]*)\}/.exec(rules)?.[1] ?? "";
  assert.match(list, /max-block-size\s*:/);
  assert.match(list, /overflow-y\s*:\s*auto/);
});

test("only Profile mounts the served companion frame", () => {
  const profile = src("windows/ProfileWindow.tsx");
  assert.match(profile, /data-skin-companion="profile"/);
  assert.match(profile, /<SkinFrame\s*\/>/);
  const settings = src("windows/SettingsWindow.tsx");
  assert.doesNotMatch(settings, /data-skin-(companion|frame|window)|<SkinFrame\b/);
});

test("the compact login-skin action keeps its accessible name", () => {
  const appearance = src("windows/settings/AppearanceTab.tsx");
  assert.match(appearance, /class="[^"]*skin-login-action"\s+aria-label="Use as login skin"/);
  assert.doesNotMatch(appearance, />\s*Use as login skin\s*</);
});

test("Save completes each Host review before submitting the next field", () => {
  const tab = src("windows/settings/ProfileTab.tsx");
  const save =
    /async function handleSaveAll\(\)[\s\S]+?(?=\n {2}async function)/.exec(tab)?.[0] ?? "";
  assert.match(save, /await handleSaveName\(/);
  assert.match(save, /await handleSaveStatusMessage\(/);
  assert.match(save, /await handleSaveBio\(/);
});
