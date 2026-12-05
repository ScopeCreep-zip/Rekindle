// Run with node --experimental-transform-types --test scripts/tests/focus-paint.mjs.
// Critique T7, BL10, H02, X07: selection is painted from semantic state and
// a focus ring only from real keyboard focus. Over every sheet the app
// imports, a rule that draws an outline under `:focus` draws it under
// `:focus-visible` (a pointer focus draws none, 00-focus.css), and no
// selected, active or current state draws a ring of its own.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const root = new URL("../../src/styles/", import.meta.url).pathname;

/** Every `.css` file under `dir`. */
function sheets(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? sheets(path) : name.endsWith(".css") ? [path] : [];
  });
}

/** Each innermost rule of `css`: its single selectors and its outline value. */
function rings(css) {
  const out = [];
  const bare = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const m of bare.matchAll(/([^{};]+)\{([^{}]*)\}/g)) {
    const outline = /(?<![-\w])outline\s*:\s*([^;]+)/.exec(m[2])?.[1].trim();
    if (!outline || outline === "none" || outline === "0") continue;
    for (const part of m[1].split(",")) out.push({ selector: part.trim(), outline });
  }
  return out;
}

const all = sheets(root).flatMap((file) =>
  rings(readFileSync(file, "utf8")).map((r) => ({ ...r, file: file.slice(root.length) }))
);

test("the sheets draw rings at all (the scan reads them)", () => {
  assert.ok(
    all.some((r) => r.selector.includes(":focus-visible")),
    "no :focus-visible ring found"
  );
});

test("a ring under :focus is a keyboard focus ring", () => {
  // The skip link is reached by the keyboard alone: its `:focus` is keyboard focus.
  const pointer = all.filter(
    (r) =>
      /:focus(?![-\w])/.test(r.selector) &&
      !r.selector.includes(":not(:focus-visible)") &&
      !r.selector.startsWith(".skip-link")
  );
  assert.deepEqual(
    pointer.map((r) => `${r.file}: ${r.selector} { outline: ${r.outline} }`),
    []
  );
});

test("no selected, active or current state draws a ring", () => {
  const state =
    /aria-selected="true"|aria-current|aria-pressed="true"|\[data-selected\]|\[data-state="(on|active)"\]|-(active|selected)\b/;
  const painted = all.filter((r) => state.test(r.selector) && !r.selector.includes(":focus"));
  assert.deepEqual(
    painted.map((r) => `${r.file}: ${r.selector} { outline: ${r.outline} }`),
    []
  );
});

test("a quiet focus (put back for a pointer user) draws no ring in the a11y layer", () => {
  const css = readFileSync(join(root, "theme/00-focus.css"), "utf8").replace(
    /\/\*[\s\S]*?\*\//g,
    ""
  );
  const layer = /@layer a11y\s*\{([\s\S]*)\}\s*$/.exec(css)?.[1] ?? "";
  assert.match(
    layer,
    /\[data-focus-quiet\]:focus-visible\s*\{[^}]*outline\s*:\s*none\s*!important/,
    "00-focus.css has no a11y-layer rule hiding the ring of a quiet focus"
  );
});
