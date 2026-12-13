// Run with node --experimental-transform-types --test scripts/tests/reflow-grid.mjs.
// crit49 (skins-a11y wl, reflowed windows): ".skin-reflow-section row-gap
// 3px / column-gap 3px" off the grid, and the reflowed frame's flex contract
// "fillsWindow: false". The root font is 12 px (global.css), so 0.25rem is
// 3 px: a spacing in rem lands on the layout grid only where its pixels do.
// The reflowed frame is laid absolutely; it fills the window only when the
// window holds it and draws no edge of its own around it.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const root = new URL("../../src/styles/", import.meta.url).pathname;
const strip = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");

function sheets(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? sheets(path) : name.endsWith(".css") ? [path] : [];
  });
}

const global = strip(readFileSync(join(root, "global.css"), "utf8"));
const rootPx = Number(/html,\s*body\s*\{[^}]*?font-size:\s*([\d.]+)px/.exec(global)?.[1]);
const gridPx = Number(/--layout-grid:\s*([\d.]+)px/.exec(global)?.[1]);

test("the root font size and the layout grid are read", () => {
  assert.ok(rootPx > 0, "no root font-size in global.css");
  assert.ok(gridPx > 0, "no --layout-grid in global.css");
});

test("every spacing given in rem lands on the layout grid", () => {
  const spacing =
    /(?<![-\w])((?:row-|column-)?gap|padding(?:-[a-z-]+)?|margin(?:-[a-z-]+)?|scroll-margin(?:-[a-z-]+)?)\s*:\s*([^;}]+)/g;
  const off = [];
  for (const file of sheets(root)) {
    for (const m of strip(readFileSync(file, "utf8")).matchAll(spacing)) {
      for (const r of m[2].matchAll(/([\d.]+)rem/g)) {
        const px = Number(r[1]) * rootPx;
        if (Math.abs(px / gridPx - Math.round(px / gridPx)) > 0.01)
          off.push(`${file.slice(root.length)}: ${m[1]}: ${m[2].trim()} (${px}px)`);
      }
    }
  }
  assert.deepEqual(off, []);
});

test("a reflowed window holds its frame and draws no edge around it", () => {
  const css = sheets(root)
    .map((f) => strip(readFileSync(f, "utf8")))
    .join("\n");
  const rules = [...css.matchAll(/([^{};]+)\{([^{}]*)\}/g)].filter((m) =>
    m[1].split(",").some((sel) => sel.trim() === '.app-frame[data-skin-layout="reflowed"]')
  );
  const body = rules.map((m) => m[2]).join(";");
  assert.match(
    body,
    /(?<![-\w])position\s*:\s*relative/,
    "the reflowed window is not the frame's containing block"
  );
  assert.match(
    body,
    /(?<![-\w])border\s*:\s*0/,
    "the reflowed window draws an edge inside the frame's"
  );
});
