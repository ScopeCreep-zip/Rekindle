// node --experimental-transform-types --test scripts/tests/skins-floor.mjs
import assert from "node:assert/strict";
import { test } from "node:test";
import { sizeWindow } from "../../e2e/app/windows.ts";

test("the resize audit accepts the served floor after actually requesting a narrower window", async () => {
  const floor = { width: 371, height: 650 };
  const requested = { width: 320, height: 650 };
  let rect;
  const requests = [];
  const browser = {
    async setWindowRect(x, y, width, height) {
      requests.push({ width, height });
      rect = { x, y, width: Math.max(width, floor.width), height };
    },
    async getWindowRect() {
      return rect;
    },
    async execute(fn) {
      return fn.toString().includes("devicePixelRatio") ? 1 : rect;
    },
  };
  await sizeWindow(browser, floor, requested);
  assert.deepEqual(requests, [requested]);
});
