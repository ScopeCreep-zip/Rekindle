// Run with node --experimental-transform-types --test scripts/tests/label-in-name.mjs.
// skins-a11y's label-in-name rule is WCAG 2.5.3 exactly: a control's
// accessible name contains the words it shows, as whole words, any case;
// starting with them is the best practice, reported apart.
import assert from "node:assert/strict";
import { test } from "node:test";

const { labelInName } = await import(
  new URL("../../e2e/app/label_in_name.ts", import.meta.url).href
);

test("a name led by the shown words meets 2.5.3 and its best practice", () => {
  // Onyx's, SpaceCowboy's and Total Chaos's Logo (served by rekindle-skin menu_names).
  assert.equal(labelInName("Rekindle window menu", "Rekindle"), "start");
  assert.equal(labelInName("rekindle  WINDOW menu", "Rekindle"), "start");
});

test("a name holding the shown words only mid-name still meets 2.5.3", () => {
  assert.equal(labelInName("Open the Rekindle menu", "Rekindle"), "within");
});

test("a real mismatch still fails", () => {
  // The name the Host served before menu_names led it with the label.
  assert.equal(labelInName("Window menu", "Rekindle"), "missing");
  // Part of a word is not the word.
  assert.equal(labelInName("Rekindler window menu", "Rekindle"), "missing");
});
