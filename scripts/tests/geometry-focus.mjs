import assert from "node:assert/strict";
import { test } from "node:test";
import { JSDOM } from "jsdom";
import { Key } from "webdriverio";
import { auditFocus } from "../../e2e/app/geometry-focus.ts";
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

function auditPage(t, keys) {
  const { window } = new JSDOM('<main class="app-frame"><button>Settings</button></main>', {
    runScripts: "outside-only",
  });
  t.after(() => window.close());
  const document = window.document;
  const marker = "data-geometry-tab";
  const reading = { checked: 1, findings: [] };
  const browser = {
    async execute(script) {
      if (typeof script === "function") return window.eval(`(${script})()`);
      assert.ok(document.hasFocus());
      assert.ok(document.documentElement.hasAttribute(marker));
      return reading;
    },
    keys: (key) => keys(key, { document, marker, window }),
  };
  return { browser, document, marker, reading };
}

test("the Tab audit starts inside the document and only measures after native delivery", async (t) => {
  const page = auditPage(t, (key, { document, marker, window }) => {
    assert.equal(key, Key.Tab);
    const start = document.activeElement;
    assert.equal(start, document.body.firstElementChild);
    assert.equal(start.tabIndex, -1);
    start.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Tab", bubbles: true }));
    assert.equal(document.documentElement.hasAttribute(marker), false);

    // jsdom cannot generate a trusted input event. Stand in for the driver's
    // acknowledgement after verifying the page rejected the synthetic Tab.
    document.documentElement.setAttribute(marker, "");
  });
  const { browser, document, marker, reading } = page;
  assert.equal(document.activeElement, document.body);
  assert.deepEqual(await auditFocus(browser, ".app-frame", []), {
    status: "measured",
    ...reading,
  });
  assert.equal(document.body.firstElementChild.className, "app-frame");
  assert.equal(document.documentElement.hasAttribute(marker), false);
});

const refusal =
  "The selected GTK window did not take keyboard focus when presented (toplevel active: false, toplevel holds the keyboard: false, webview is its focus widget: true)";

test("a GTK focus refusal reports why the audit was not measurable", async (t) => {
  const { browser, document } = auditPage(t, () => {
    throw new Error(`WebDriverError: ${refusal} when running "actions" with method "POST"`);
  });
  document.hasFocus = () => false;
  assert.deepEqual(await auditFocus(browser, ".app-frame", []), {
    status: "not measurable here",
    reason: refusal,
  });
  assert.equal(document.body.firstElementChild.className, "app-frame");
});

test("a focus refusal on a focused page and unrelated driver errors fail the audit", async (t) => {
  const { browser, document } = auditPage(t, () => {
    throw new Error(refusal);
  });
  await assert.rejects(auditFocus(browser, ".app-frame", []), /did not take keyboard focus/);
  document.hasFocus = () => false;
  browser.keys = () => {
    throw new Error("Native key dispatch channel closed");
  };
  await assert.rejects(auditFocus(browser, ".app-frame", []), /dispatch channel closed/);
});
