// Run with node --experimental-transform-types --test scripts/tests/squeeze.mjs.
// crit49 branding x11: the spec asked a reflowing window for 327 px (its
// 407 px minimum less 80), below the 396 px floor the desktop holds it to;
// the viewport stayed at 396 and the spec failed in 9 packs. A squeeze is
// the served floor, read from the window, never a literal.
import assert from "node:assert/strict";
import { test } from "node:test";

const { squeezedSize } = await import("../../e2e/app/squeeze.ts");

test("a window squeezes to its served floor, which it can take", () => {
  const limits = { min: { width: 407, height: 341 }, floor: { width: 396, height: 282 } };
  const size = squeezedSize(limits);
  assert.deepEqual(size, { width: 396, height: 282 });
  assert.ok(size.width >= limits.floor.width && size.height >= limits.floor.height);
  assert.ok(size.width < limits.min.width || size.height < limits.min.height);
});

test("a floor below the minimum on one axis still reflows the window", () => {
  const limits = { min: { width: 287, height: 270 }, floor: { width: 287, height: 200 } };
  assert.deepEqual(squeezedSize(limits), { width: 287, height: 200 });
});

test("a window whose floor is its minimum cannot be squeezed to reflow", () => {
  assert.throws(
    () => squeezedSize({ min: { width: 396, height: 282 }, floor: { width: 396, height: 282 } }),
    /cannot be squeezed/
  );
});
