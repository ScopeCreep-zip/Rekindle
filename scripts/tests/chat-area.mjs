import assert from "node:assert/strict";
import { test } from "node:test";
import { chatAreaInsets } from "../../src/components/skin-tree/chat_area.ts";

const slot = { left: 18, top: 54, right: 389, bottom: 295 };

test("the authored transcript leaves room for a button overlapping its right edge", () => {
  const info = { left: 381, top: 180, right: 407, bottom: 204 };
  assert.deepEqual(chatAreaInsets(slot, [info]), [0, 8, 0, 0]);
  assert.deepEqual(chatAreaInsets(slot, [{ ...info, left: 390 }]), [0, 0, 0, 0]);
});

test("the authored transcript also leaves room for controls crossing other edges", () => {
  const header = { left: 64, top: 40, right: 88, bottom: 63 };
  const footer = { left: 42, top: 288, right: 80, bottom: 308 };
  assert.deepEqual(chatAreaInsets(slot, [header, footer]), [9, 0, 7, 0]);
});
