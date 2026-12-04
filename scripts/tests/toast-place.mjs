// Run with node --experimental-transform-types --test scripts/tests/toast-place.mjs.
// Linux critique: the buddy list's join-withdrawn and "Joined community!"
// toasts, at x36-357 y586-637 in a 368x650 window, covered the Enter/Delete
// bar and Create Room and ran to the frame edge. The stack now takes a band
// of the window's body (its content area, by served role) that no control
// crosses (`components/common/toast_place.ts`); these check the geometry
// and that the sheet lays the stack where it is placed.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const { placeToast } = await import(new URL("src/components/common/toast_place.ts", root).href);

/** The oracle's own geometry, not the module's. */
const intersects = (a, b) =>
  a.left < b.left + b.width &&
  b.left < a.left + a.width &&
  a.top < b.top + b.height &&
  b.top < a.top + a.height;
const contains = (o, i) =>
  i.left >= o.left - 0.5 &&
  i.top >= o.top - 0.5 &&
  i.left + i.width <= o.left + o.width + 0.5 &&
  i.top + i.height <= o.top + o.height + 0.5;

const box = (left, top, width, height, weak) =>
  weak ? { left, top, width, height, weak: true } : { left, top, width, height };
const need = (height, minHeight = Math.min(height, 32), inset = 4) => ({
  height,
  minHeight,
  inset,
});

/** The placement's box is inside region `region` (less the inset) and crosses none of `controls`. */
function assertClear(place, regions, controls, inset = 4) {
  assert.ok(place, "a place is found");
  const r = regions[place.region];
  const inner = {
    left: r.left + inset,
    top: r.top + inset,
    width: r.width - 2 * inset,
    height: r.height - 2 * inset,
  };
  assert.ok(
    contains(inner, place.box),
    `${JSON.stringify(place.box)} inside ${JSON.stringify(inner)}`
  );
  for (const c of controls)
    assert.ok(
      !intersects(place.box, c),
      `${JSON.stringify(place.box)} crosses the control ${JSON.stringify(c)}`
    );
}

test("the finding: the buddy list's toast sits in its body, above the action bar", () => {
  // 368x650 window; the views node inside the frame; rows at its top, the
  // Enter/Delete bar and Create Room at its foot (where the toast was).
  const views = box(10, 110, 348, 530);
  const rows = [0, 1, 2, 3].map((i) => box(12, 114 + i * 20, 344, 20, true));
  const actionBar = box(10, 586, 348, 26);
  const createRoom = box(36, 614, 140, 22);
  const controls = [...rows, actionBar, createRoom];
  const place = placeToast([views], controls, need(51));
  assertClear(place, [views], controls);
  assert.equal(place.clear, "all");
  assert.equal(place.box.top + place.box.height, 586, "sat on the bar's top, nearest it");
  assert.ok(place.box.left >= 14 && place.box.left + place.box.width <= 354, "off the frame edge");
});

test("the lowest band that holds the whole stack wins", () => {
  const body = box(0, 0, 200, 400);
  const controls = [box(0, 100, 200, 20), box(0, 300, 200, 20)];
  const place = placeToast([body], controls, need(60));
  assertClear(place, [body], controls);
  assert.equal(place.box.top + place.box.height, 396, "the foot band, less the inset");
  // The band below the last control is too short (76 px less the inset) for 90.
  const tall = placeToast([body], controls, need(90));
  assertClear(tall, [body], controls);
  assert.equal(tall.box.top + tall.box.height, 300);
});

test("a stack no band holds takes the tallest band that holds one toast, and scrolls", () => {
  const body = box(0, 0, 200, 300);
  const controls = [box(0, 80, 200, 20), box(0, 200, 200, 20)];
  const place = placeToast([body], controls, need(500, 30));
  assertClear(place, [body], controls);
  assert.equal(place.box.top, 100);
  assert.equal(place.box.height, 100, "capped to the band");
});

test("a list full of rows gives up the rows, never a button or the action bar", () => {
  const body = box(0, 0, 300, 400);
  const rows = Array.from({ length: 20 }, (_, i) => box(0, i * 20, 300, 20, true));
  const bar = box(0, 360, 300, 40);
  const add = box(10, 10, 60, 20);
  const controls = [...rows, bar, add];
  const place = placeToast([body], controls, need(50));
  assert.equal(place.clear, "strong");
  assertClear(place, [body], [bar, add]);
  assert.equal(place.box.top + place.box.height, 360);
});

test("regions are tried in order: a full first region yields to the next", () => {
  const content = box(0, 0, 300, 100);
  const reflowBody = box(0, 0, 300, 600);
  const controls = [box(0, 0, 300, 100), box(0, 560, 300, 40)];
  const place = placeToast([content, reflowBody], controls, need(60));
  assert.equal(place.region, 1);
  assertClear(place, [content, reflowBody], controls);
});

test("a clear band in a later region beats giving up rows in the first", () => {
  const content = box(0, 0, 300, 200);
  const other = box(0, 300, 300, 200);
  const rows = Array.from({ length: 10 }, (_, i) => box(0, i * 20, 300, 20, true));
  const place = placeToast([content, other], rows, need(40));
  assert.equal(place.clear, "all");
  assert.equal(place.region, 1);
  assertClear(place, [content, other], rows);
});

test("with no band anywhere, the stack sits over the first region's foot, inside it", () => {
  const body = box(0, 0, 200, 100);
  const controls = [box(0, 0, 200, 100)];
  const place = placeToast([body], controls, need(40));
  assert.equal(place.clear, "none");
  assert.ok(contains(box(4, 4, 192, 92), place.box));
  assert.equal(place.box.top + place.box.height, 96);
});

test("no region, no place; a region smaller than its inset holds nothing", () => {
  assert.equal(placeToast([], [], need(40)), null);
  assert.equal(placeToast([box(0, 0, 6, 6)], [], need(40)), null);
});

test("controls outside the region, or only touching its band, do not block it", () => {
  const body = box(100, 100, 200, 200);
  const controls = [box(0, 0, 90, 400), box(310, 0, 50, 400), box(100, 250, 200, 50)];
  const place = placeToast([body], controls, need(60));
  assertClear(place, [body], controls);
  assert.equal(place.box.top + place.box.height, 250, "touching the control's top edge only");
});

test("any layout: a clear placement is inside its region and crosses no control it is clear of", () => {
  let seed = 7;
  const rand = (n) => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return Math.floor((seed / 2147483648) * n);
  };
  for (let run = 0; run < 500; run++) {
    const regions = Array.from({ length: 1 + rand(3) }, () =>
      box(rand(100), rand(100), 80 + rand(300), 60 + rand(500))
    );
    const controls = Array.from({ length: rand(25) }, () =>
      box(rand(400), rand(600), 4 + rand(300), 4 + rand(60), rand(2) === 0)
    );
    const want = need(20 + rand(200), 20 + rand(20));
    const place = placeToast(regions, controls, want);
    assert.ok(place, `run ${run}: a region always holds a place`);
    if (place.clear === "all") assertClear(place, regions, controls);
    if (place.clear === "strong")
      assertClear(
        place,
        regions,
        controls.filter((c) => !c.weak)
      );
    if (place.clear !== "none")
      assert.ok(place.box.height >= Math.min(want.height, want.minHeight));
    else assert.ok(contains(regions[0], place.box));
  }
});

test("the sheet lays the stack at its placed box, out of the page's flow", () => {
  const css = readFileSync(new URL("src/styles/theme/08-community-events.css", root), "utf8");
  const rule = (sel) => {
    const at = css.indexOf(`${sel} {`);
    assert.ok(at >= 0, `${sel} has a rule`);
    return css.slice(at, css.indexOf("}", at));
  };
  const shown = rule(".toast-container:has(.toast-item)");
  for (const decl of [
    "position: fixed",
    "inset-block-start: var(--toast-top",
    "inset-inline-start: var(--toast-left",
    "inline-size: var(--toast-width",
    "max-block-size: var(--toast-max-height",
    "pointer-events: none",
  ])
    assert.ok(shown.includes(decl), `the shown stack has ${decl}`);
  const item = rule(".toast-item");
  assert.ok(item.includes("pointer-events: auto"), "a toast takes its own presses");
  assert.ok(item.includes("max-inline-size: min(320px, 100%)"), "a toast never outgrows its band");
  assert.ok(
    !/#root:has\(> \.toast-container/.test(css),
    "the stack no longer pushes the window's frame down in flow"
  );
});
