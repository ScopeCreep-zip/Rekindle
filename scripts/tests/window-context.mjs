import assert from "node:assert/strict";
import { test } from "node:test";
import { JSDOM } from "jsdom";
import { inWindow } from "../../e2e/app/window-context.ts";

test("call and game assertions inspect their own app windows", async (t) => {
  const windows = {
    "chat-group": new JSDOM('<div class="game-lobby">Lobby</div>').window,
    "call-active": new JSDOM('<div class="active-call-panel">Call connected</div>').window,
    "buddy-list": new JSDOM('<div class="buddy-item">Alice playing Counter-Strike 2</div>').window,
  };
  t.after(() => Object.values(windows).forEach((window) => window.close()));
  let current = "chat-group";
  const driver = {
    getWindowHandle: async () => current,
    getWindowHandles: async () => Object.keys(windows),
    switchToWindow: async (handle) => {
      current = handle;
    },
  };
  for (const [handle, selector] of [
    ["call-active", ".active-call-panel"],
    ["buddy-list", ".buddy-item"],
  ]) {
    await t.test(selector, async () => {
      const found = await inWindow(
        driver,
        (candidate) => candidate === handle,
        async () => windows[current].document.querySelector(selector)?.textContent,
        500
      );
      assert.ok(found, `${selector} must be read in ${handle}`);
      assert.equal(current, "chat-group", "return to the open conversation");
    });
  }
});
