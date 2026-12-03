// Run with node --experimental-transform-types --test scripts/tests/menu-place.mjs.
// Plan item 14 (menu sweep D3, D7): a menu never runs off its window. It
// flips to the other side of its opener, slides along it to stay in, and
// scrolls inside the height left to it; a context menu opens at the pointer
// on its row, else under the row. The placement is Kobalte's popper
// (floating-ui) run with our options (`components/menu/menu_place.ts`), so
// these run the same floating-ui with Kobalte 0.13's middleware order
// (`@kobalte/core` chunk LMWVDFW6.js: offset, flip, shift, size) over a
// window-sized clipping box, and check the sheet keeps the panel measurable.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, realpathSync } from "node:fs";
import { createRequire } from "node:module";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const place = await import(new URL("src/components/menu/menu_place.ts", root).href);
const { CASCADE_FIT, CONTEXT_FIT, MENU_FIT, contextAnchorFor } = place;

/** Where one trigger's context menu opens for a request at `pointer` (null:
 *  none reported) on a row at `row`, through the trigger's own tracker. */
function contextAnchor(pointer, row) {
  const anchor = contextAnchorFor();
  const listeners = [];
  anchor.track({ addEventListener: (type, fn, opts) => listeners.push({ type, fn, opts }) });
  assert.deepEqual(
    listeners.map((l) => [l.type, l.opts?.capture]),
    [["contextmenu", true]],
    "read before Kobalte's own handler"
  );
  if (pointer) listeners[0].fn({ clientX: pointer.x, clientY: pointer.y });
  return anchor.root.getAnchorRect({ getBoundingClientRect: () => row });
}

// floating-ui as Kobalte resolves it.
const kobalte = realpathSync(new URL("node_modules/@kobalte/core/package.json", root));
const dom = createRequire(kobalte).resolve("@floating-ui/dom");
const { computePosition, flip, offset, shift, size } = createRequire(dom)("@floating-ui/core");

/** Kobalte's popper with `fit`, for a menu of `menu` size at `anchor`, in a `win` window. */
async function placeMenu(fit, anchor, menu, win, placement = "bottom-start") {
  let available = Number.POSITIVE_INFINITY;
  const middleware = [offset({ mainAxis: 0 })];
  if (fit.flip !== false) middleware.push(flip({ padding: fit.overflowPadding }));
  if (fit.slide || fit.overlap) {
    middleware.push(
      shift({ mainAxis: fit.slide, crossAxis: fit.overlap, padding: fit.overflowPadding })
    );
  }
  middleware.push(
    size({
      padding: fit.overflowPadding,
      apply({ availableHeight }) {
        available = Math.floor(availableHeight);
      },
    })
  );
  const platform = {
    getElementRects: () => ({ reference: anchor, floating: { x: 0, y: 0, ...menu } }),
    getDimensions: () => menu,
    getClippingRect: () => ({ x: 0, y: 0, width: win.width, height: win.height }),
  };
  const pos = await computePosition({}, {}, { placement, middleware, platform });
  // The panel takes at most the height left to it and scrolls (26-menus.css).
  const height = Math.min(menu.height, available);
  return { ...pos, height, scrolls: height < menu.height };
}

// The sweep's case: the Rekindle menu (11 items, 3 separators, ~280 px) off
// a title near the top of a 407 x 301 window.
const WIN = { width: 407, height: 301 };
const inside = (r, w) =>
  r.x >= 0 && r.y >= 0 && r.x + w <= WIN.width && r.y + r.height <= WIN.height;

test("a menu taller than the room left scrolls inside the window instead of running off", async () => {
  const r = await placeMenu(
    MENU_FIT,
    { x: 40, y: 20, width: 60, height: 20 },
    { width: 160, height: 280 },
    WIN
  );
  assert.equal(r.placement, "bottom-start");
  assert.ok(r.scrolls, "the panel is capped and scrolls");
  assert.ok(inside(r, 160), `menu at ${r.x},${r.y} ${r.height}px tall leaves the window`);
});

test("a menu flips above an opener near the window's bottom", async () => {
  const r = await placeMenu(
    MENU_FIT,
    { x: 40, y: 260, width: 60, height: 20 },
    { width: 160, height: 150 },
    WIN
  );
  assert.equal(r.placement, "top-start");
  assert.equal(r.scrolls, false);
  assert.ok(inside(r, 160));
});

test("a menu slides back inside from an opener at the window's right edge", async () => {
  const r = await placeMenu(
    MENU_FIT,
    { x: 380, y: 20, width: 24, height: 20 },
    { width: 160, height: 100 },
    WIN
  );
  assert.ok(r.x <= WIN.width - MENU_FIT.overflowPadding - 160, `x ${r.x}`);
  assert.ok(inside(r, 160));
});

test("a context menu or a cascade may cover its opener to stay inside a narrow window", async () => {
  assert.equal(CONTEXT_FIT.overlap, true);
  assert.equal(CASCADE_FIT.overlap, true);
  // A cascade off a row filling a 300 px buddy list: no room either side.
  const narrow = { width: 300, height: 400 };
  const r = await placeMenu(
    CONTEXT_FIT,
    { x: 150, y: 100, width: 0, height: 0 },
    { width: 200, height: 120 },
    narrow,
    "right-start"
  );
  assert.ok(r.x >= 0 && r.x + 200 <= narrow.width, `x ${r.x}`);
});

test("a context menu opens at the pointer on its row", () => {
  const row = { left: 10, top: 200, width: 280, height: 18 };
  assert.deepEqual(contextAnchor({ x: 60, y: 205 }, row), { x: 60, y: 205, width: 0, height: 0 });
});

test("a press reported away from its row opens the menu under the row, not across the window (D7)", () => {
  const row = { left: 10, top: 330, width: 280, height: 18 };
  // Combat's buddy context menu opened at (55, 30) for a row ~300 px lower.
  assert.deepEqual(contextAnchor({ x: 55, y: 30 }, row), { x: 26, y: 348, width: 0, height: 0 });
  assert.deepEqual(contextAnchor({ x: 0, y: 0 }, row), { x: 26, y: 348, width: 0, height: 0 });
  assert.deepEqual(contextAnchor(null, row), { x: 26, y: 348, width: 0, height: 0 });
});

// The sheet: a panel out of flow leaves Kobalte's positioner 0 x 0, which
// floating-ui never flips, slides or caps.
const sheets = readdirSync(new URL("src/styles/theme/", root))
  .filter((f) => f.endsWith(".css"))
  .map((f) => [f, readFileSync(new URL(`src/styles/theme/${f}`, root), "utf8")]);
const PANELS = [".context-menu", ".menu-dropdown", ".status-picker-dropdown"];

test("no sheet takes a menu panel out of its positioner's flow", () => {
  for (const [file, css] of sheets) {
    for (const [, selectors, body] of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const names = selectors.split(",").map((s) => s.trim());
      if (!names.some((n) => PANELS.includes(n))) continue;
      assert.doesNotMatch(body, /position:\s*(absolute|fixed)/, `${file}: ${names.join(", ")}`);
    }
  }
});

test("the panel is capped to the popper's available height and scrolls", () => {
  const css = sheets.find(([f]) => f === "26-menus.css")?.[1] ?? "";
  const panel = css.match(/\.context-menu,\s*\.menu-dropdown\s*\{([^}]*)\}/)?.[1] ?? "";
  assert.match(panel, /max-height:\s*var\(--kb-popper-content-available-height\)/);
  assert.match(panel, /overflow-y:\s*auto/);
  assert.match(panel, /position:\s*relative/);
});

test("every menu root in the app takes the shared fit", () => {
  const files = [];
  const walk = (dir) => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      const p = new URL(e.name + (e.isDirectory() ? "/" : ""), dir);
      if (e.isDirectory()) walk(p);
      else if (e.name.endsWith(".tsx")) files.push(p);
    }
  };
  walk(new URL("src/", root));
  for (const file of files) {
    // Code only: a comment may name a root.
    const src = readFileSync(file, "utf8")
      .split("\n")
      .filter((line) => !/^\s*(\*|\/\/|\/\*)/.test(line))
      .join("\n");
    for (const m of src.matchAll(
      /<(Menubar\.Menu|DropdownMenu|ContextMenu)\b(?!\.)([\s\S]*?)>\s*$/gm
    )) {
      assert.match(
        m[2] ?? "",
        /\{\.\.\.(MENU_FIT|CONTEXT_FIT)\}/,
        `${file.pathname}: <${m[1]}${m[2] ?? ""}>`
      );
    }
  }
});
