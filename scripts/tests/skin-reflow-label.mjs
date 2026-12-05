// Run with node --experimental-transform-types --test scripts/tests/skin-reflow-label.mjs.
// What a node's label draws in each layout (ADR 0024). Linux crit49: Simple
// X's reflowed `XfireMenuText` (served Text, "Rekindle") drew its authored
// label's Rekindle mark beside the Logo's, two flames and an unlabelled
// first menu. A node the Host shows as Text draws its words and no glyph.
import assert from "node:assert/strict";
import { test } from "node:test";

const { drawnLabel } = await import(
  new URL("../../src/components/skin-tree/nodeQueries.ts", import.meta.url).href
);

const titled = { text: "Rekindle", glyph: "rekindleMarkSmall" };
const served = (show, label) => ({ id: "XfireMenuText", section: "actions", show, label });

test("a node the Host shows as Text draws its words, never its glyph", () => {
  assert.deepEqual(drawnLabel(titled, served("text", "REKINDLE")), { text: "REKINDLE" });
});

test("authored and Icon nodes keep their label and glyph; other shows draw none", () => {
  assert.deepEqual(drawnLabel(titled, undefined), titled);
  assert.deepEqual(drawnLabel(titled, served("icon")), titled);
  for (const show of ["none", "group", "mount", "cover"])
    assert.equal(drawnLabel(titled, served(show)), undefined, show);
  assert.equal(drawnLabel(undefined, served("text")), undefined);
});
