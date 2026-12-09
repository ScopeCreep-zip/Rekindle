import assert from "node:assert/strict";
import { test } from "node:test";
import * as probe from "./painted.ts";

test("ink persists across captures taken with the glyph in the same state", () => {
  const rgba = (red) => Uint8Array.of(red, 0, 0, 255);
  const first = rgba(1);
  const second = rgba(2);
  const third = rgba(3);
  const fourth = rgba(4);
  assert.equal(probe.pixelChanged?.(first, second, 0, { shown: fourth, hidden: third }), false);
  assert.equal(probe.pixelChanged?.(first, second, 0, { shown: first, hidden: third }), false);
  assert.equal(probe.pixelChanged?.(first, second, 0, { shown: first, hidden: second }), true);
});
