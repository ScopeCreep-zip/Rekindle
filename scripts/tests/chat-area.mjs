import assert from "node:assert/strict";
import { test } from "node:test";
import { JSDOM } from "jsdom";
import * as geometry from "../../src/components/skin-tree/chat_area.ts";

const slot = { left: 18, top: 54, right: 389, bottom: 295 };

test("the authored transcript leaves room for a button overlapping its right edge", () => {
  const info = { left: 381, top: 180, right: 407, bottom: 204 };
  assert.deepEqual(geometry.chatAreaInsets(slot, [info]), [0, 8, 0, 0]);
  assert.deepEqual(geometry.chatAreaInsets(slot, [{ ...info, left: 390 }]), [0, 0, 0, 0]);
});

test("the authored transcript also leaves room for controls crossing other edges", () => {
  const header = { left: 64, top: 40, right: 88, bottom: 63 };
  const footer = { left: 42, top: 288, right: 80, bottom: 308 };
  assert.deepEqual(geometry.chatAreaInsets(slot, [header, footer]), [9, 0, 7, 0]);
});

test("an authored title clears caption buttons on its line at each width", () => {
  const title = { left: 58, right: 739, top: 21, bottom: 38 };
  const left = { left: 45, right: 62, top: 18, bottom: 42 };
  const right = { left: 734, right: 758, top: 18, bottom: 42 };
  const offLine = { ...right, left: 720, top: 39, bottom: 63 };
  assert.deepEqual(geometry.chatTitleInsets(title, [left, right, offLine]), [4, 5]);
  assert.deepEqual(geometry.chatTitleInsets(title, [left, { ...right, left: 740 }]), [4, 0]);
});

test("the authored community layout needs no inset when served targets stop at its slot", (t) => {
  const { window } = new JSDOM(`
    <div class="skin-tree">
      <div data-skin-role="slot:chatArea"></div>
      <div data-skin-role="button" role="button"></div>
    </div>
  `);
  t.after(() => window.close());
  const original = Object.getOwnPropertyDescriptors(globalThis);
  const globals = {
    window,
    Element: window.Element,
    MutationObserver: window.MutationObserver,
    ResizeObserver: class {
      observe() {}
      disconnect() {}
    },
  };
  Object.assign(globalThis, globals);
  t.after(() => {
    for (const key of Object.keys(globals)) {
      if (original[key]) Object.defineProperty(globalThis, key, original[key]);
      else delete globalThis[key];
    }
  });
  const slot = window.document.querySelector('[data-skin-role="slot:chatArea"]');
  const button = window.document.querySelector('[role="button"]');
  for (const [slotBox, buttonBox, oldInset] of [
    [[7, 77, 750, 500], [757, 293, 20, 115], 4],
    [[18, 54, 750, 500], [768, 302, 18, 54], 6],
  ]) {
    slot.getBoundingClientRect = () => new window.DOMRect(...slotBox);
    const [left, top, , height] = buttonBox;
    button.getBoundingClientRect = () => new window.DOMRect(left - oldInset, top, 24, height);
    const stop = geometry.fitChatArea(slot);
    assert.equal(slot.style.getPropertyValue("--chat-area-insets"), `0px ${oldInset}px 0px 0px`);
    button.getBoundingClientRect = () => new window.DOMRect(...buttonBox);
    window.dispatchEvent(new window.Event("resize"));
    assert.equal(slot.style.getPropertyValue("--chat-area-insets"), "0px 0px 0px 0px");
    stop();
  }
});
