import assert from "node:assert/strict";
import { test } from "node:test";
import { focusIndicators } from "../../e2e/app/geometry-page.ts";

function measure({ ring = true, systemFocus = true, clipped = false } = {}) {
  const menu = {
    dataset: { skinNode: "FileMenu" },
    scrollIntoView() {},
    closest: () => null,
    matches: (selector) =>
      selector === ".skin-menu" ||
      (selector === ":focus-visible" && document.activeElement === menu && systemFocus),
    focus: () => {
      document.activeElement = menu;
    },
    blur: () => {
      document.activeElement = null;
    },
    getBoundingClientRect: () => ({ left: 10, top: 10, width: 30, height: 20 }),
  };
  globalThis.document = {
    hasFocus: () => systemFocus,
    // Reproduce the menu already being the active element at audit entry.
    activeElement: menu,
  };
  globalThis.window = {
    __geo: {
      INTERACTIVE: "button",
      shown: () => true,
      describe: () => "FileMenu",
      visibleRect: (_el, box) => (clipped ? { ...box, w: box.w - 2 } : box),
    },
  };
  globalThis.getComputedStyle = () => {
    const drawn = ring && menu.matches(":focus-visible");
    return {
      outlineStyle: drawn ? "solid" : "none",
      outlineWidth: drawn ? "2px" : "0px",
      outlineColor: "rgb(255, 255, 255)",
      outlineOffset: "2px",
      boxShadow: "none",
    };
  };
  return focusIndicators({ querySelectorAll: () => [menu] }, [[], true]);
}

test("a menu already focused gets an unfocused baseline for its keyboard ring", () => {
  assert.deepEqual(measure(), { checked: 1, findings: [], menu: "FileMenu" });
});

test("a genuinely missing or clipped keyboard ring is reported", () => {
  assert.deepEqual(measure({ ring: false }).findings, [{ el: "FileMenu", why: "no indicator" }]);
  assert.match(measure({ clipped: true }).findings[0].why, /^ring clipped/);
});

test("the audit cannot measure DOM focus in a window that lacks system focus", () => {
  assert.throws(() => measure({ systemFocus: false }), /lost keyboard focus/);
});
