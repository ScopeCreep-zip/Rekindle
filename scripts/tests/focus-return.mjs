// Run with node --experimental-transform-types --test scripts/tests/focus-return.mjs.
// Critique T7 (crit49): rings at rest on the status arrow, Help and the
// active tab after a menu or dialog closed or a skin root was rebuilt. Focus
// the app puts back paints its ring only for a keyboard user: after a
// pointer press it is `focus({ focusVisible: false })`; a fresh skin root's
// focus comes back as it was recorded.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

const listeners = {};
let active = null;
const body = { tagName: "BODY" };
globalThis.HTMLElement = class {};
globalThis.Element = globalThis.HTMLElement;
globalThis.CSS = { escape: (s) => s };
globalThis.document = {
  body,
  get activeElement() {
    return active ?? body;
  },
  addEventListener(type, fn) {
    listeners[type] = [...(listeners[type] ?? []), fn];
  },
  removeEventListener() {},
  querySelector: () => root,
  querySelectorAll: (sel) => (sel === "[data-focus-quiet]" ? [...made].filter((e) => e.quiet) : []),
};
const made = new Set();
const fire = (type, init = {}) => {
  for (const fn of listeners[type] ?? []) fn({ type, ...init });
};

/** A fake focusable element recording each focus call's options. */
function control(id) {
  const el = new HTMLElement();
  el.id = id;
  el.isConnected = true;
  el.calls = [];
  el.dataset = { skinNode: id };
  el.focus = (options) => {
    el.calls.push(options);
    active = el;
  };
  el.closest = (sel) => (sel.includes("data-skin-node") || sel.includes("skin-tree") ? el : null);
  el.matches = () => el.visible === true;
  el.blurs = [];
  el.setAttribute = (name) => {
    if (name === "data-focus-quiet") el.quiet = true;
  };
  el.removeAttribute = (name) => {
    if (name === "data-focus-quiet") el.quiet = false;
  };
  el.addEventListener = (type, fn) => {
    if (type === "blur") el.blurs.push(fn);
  };
  el.blur = () => {
    for (const fn of el.blurs.splice(0)) fn({ type: "blur" });
  };
  made.add(el);
  return el;
}
const nodes = new Map();
const root = {
  querySelector: (sel) => nodes.get(/data-skin-node="([^"]+)"/.exec(sel)?.[1]) ?? null,
};

const utils = new URL("../../src/utils/", import.meta.url);
const tree = new URL("../../src/components/skin-tree/tree_memory.ts", import.meta.url);
registerHooks({
  resolve(specifier, context, next) {
    const parent = context.parentURL?.split("?")[0];
    if ((parent?.startsWith(utils.href) || parent === tree.href) && /^\.\.?\//.test(specifier)) {
      return { url: new URL(`${specifier}.ts`, parent).href, shortCircuit: true };
    }
    return next(specifier, context);
  },
});
const { returnFocusToOpener, returnFocusToTrigger } = await import(
  new URL("dialog_focus.ts", utils).href
);
const { recordUi, restoreUi } = await import(tree.href);

const event = () => ({
  prevented: false,
  get defaultPrevented() {
    return this.prevented;
  },
  preventDefault() {
    this.prevented = true;
  },
});

test("a dialog closed after a pointer press gives focus back without a ring", () => {
  const opener = control("opener");
  active = opener;
  const h = returnFocusToOpener();
  h.onOpenAutoFocus(event());
  fire("pointerdown");
  const e = event();
  h.onCloseAutoFocus(e);
  assert.equal(e.prevented, true);
  assert.deepEqual(opener.calls.at(-1), { preventScroll: true, focusVisible: false });
});

test("a dialog closed from the keyboard gives focus back with its ring", () => {
  const opener = control("opener");
  active = opener;
  const h = returnFocusToOpener();
  h.onOpenAutoFocus(event());
  fire("keydown", { key: "Escape" });
  h.onCloseAutoFocus(event());
  assert.deepEqual(opener.calls.at(-1), { preventScroll: true, focusVisible: true });
});

test("a modifier key alone is no keyboard use", () => {
  fire("pointerdown");
  fire("keydown", { key: "Shift" });
  const trigger = control("arrow");
  const back = returnFocusToTrigger();
  back.trigger(trigger);
  const e = event();
  back.onCloseAutoFocus(e);
  assert.equal(e.prevented, true);
  assert.deepEqual(trigger.calls.at(-1), { preventScroll: true, focusVisible: false });
});

test("a menu's trigger gone from the page is left to the menu", () => {
  const trigger = control("gone");
  trigger.isConnected = false;
  const back = returnFocusToTrigger();
  back.trigger(trigger);
  const e = event();
  back.onCloseAutoFocus(e);
  assert.equal(e.prevented, false);
  assert.equal(trigger.calls.length, 0);
});

test("a rebuilt skin root's focus comes back as it was recorded", () => {
  const stop = recordUi("w");
  for (const visible of [false, true]) {
    const before = control("Help");
    before.visible = visible;
    fire("focusin", { target: before });
    const after = control("Help");
    nodes.set("Help", after);
    active = null;
    restoreUi("w");
    assert.deepEqual(after.calls.at(-1), { preventScroll: true, focusVisible: visible });
  }
  stop();
});

// Linux (#83): rings at rest on Help and the status arrow of six packs after
// their menus closed. FocusOptions.focusVisible is not honoured by every
// WebKit the app runs on (WebKit bug 242456 landed in 2023, after the
// WebKitGTK 2.40 floor), so focus put back for a pointer user is also marked
// quiet, a mark the a11y layer draws no ring under (00-focus.css), until the
// user's next key or the element's blur.
test("focus put back after a pointer press is quiet until the next key", () => {
  fire("pointerdown");
  const trigger = control("help");
  const back = returnFocusToTrigger();
  back.trigger(trigger);
  back.onCloseAutoFocus(event());
  assert.equal(trigger.quiet, true, "no quiet mark after a pointer close");
  fire("keydown", { key: "ArrowDown" });
  assert.equal(trigger.quiet, false, "a key press left the mark on");
});

test("a quiet mark goes with the focus", () => {
  fire("pointerdown");
  const trigger = control("arrow");
  const back = returnFocusToTrigger();
  back.trigger(trigger);
  back.onCloseAutoFocus(event());
  trigger.blur();
  assert.equal(trigger.quiet, false);
});

test("focus put back for a keyboard user carries no quiet mark", () => {
  fire("keydown", { key: "Escape" });
  const trigger = control("menu");
  trigger.quiet = true;
  const back = returnFocusToTrigger();
  back.trigger(trigger);
  back.onCloseAutoFocus(event());
  assert.equal(trigger.quiet, false);
});

test("closing a menu preserves focus claimed by another menu", () => {
  const trigger = control("closed-menu");
  const other = control("open-menu");
  const back = returnFocusToTrigger();
  back.trigger(trigger);
  active = other;
  const e = event();
  e.preventDefault(); // Kobalte has found a focusable element outside the closing menu.
  back.onCloseAutoFocus(e);
  assert.equal(active, other);
  assert.equal(trigger.calls.length, 0);
});
