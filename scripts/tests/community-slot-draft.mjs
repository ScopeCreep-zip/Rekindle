import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const spec = readFileSync(
  new URL("../../e2e/app/specs/solo/community-slots.e2e.ts", import.meta.url),
  "utf8"
);

test("the skin-switch probe types the whole draft into the composer before switching", () => {
  const probe = spec.slice(spec.indexOf('it("a skin switch keeps'));
  assert.match(probe, /await field\.addValue\(draft\)/, "send the draft in a single text run");
  assert.match(probe, /expect\(await field\.getValue\(\)\)\.toEqual\(draft\)/);
});
