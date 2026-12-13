// Run with node --experimental-transform-types --test scripts/tests/skin-picker-owner.mjs.
// crit49 Settings: the accessibility pointer's "Use Symbiosis (Accessible)"
// and that skin's radio were two controls for one action (the Host's one
// `select_skin` intent, rekindle-types intent table). The radio group owns
// picking a skin; the pointer is words describing the group (plan SK14).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const src = readFileSync(
  new URL("../../src/windows/settings/AppearanceTab.tsx", import.meta.url),
  "utf8"
);

test("one control in Appearance selects a skin: its radio", () => {
  const calls = [...src.matchAll(/commands\.selectSkin\(/g)];
  assert.equal(calls.length, 1, "selectSkin is called from more than one control");
  const at = calls[0].index;
  const radio = src.lastIndexOf('type="radio"', at);
  assert.ok(radio !== -1 && at - radio < 400, "the one selectSkin call is not the radio's");
});

test("the pointer to the accessible skin describes the radio group and holds no control", () => {
  const hint = /<div id="([^"]+)" class="settings-hint skin-alternate">([\s\S]*?)<\/div>/.exec(src);
  assert.ok(hint, "no pointer with an id");
  assert.doesNotMatch(hint[2], /<button|<a\s|<input/);
  assert.match(
    src,
    new RegExp(`role="radiogroup"[\\s\\S]{0,120}aria-describedby=\\{[^}]*"${hint[1]}"`)
  );
});
