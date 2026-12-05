import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { JSDOM } from "jsdom";

const SCRIPT = readFileSync(
  new URL("../../src-tauri/src/webdriver/observer_diagnostics.js", import.meta.url),
  "utf8"
);

test("the WebDriver diagnostics count callbacks by site, then reset", async (t) => {
  const { window } = new JSDOM("<div id=a></div>", { runScripts: "outside-only" });
  t.after(() => window.close());
  window.requestAnimationFrame = (callback) => window.setTimeout(() => callback(0), 0);
  window.eval(SCRIPT);
  const observer = new window.MutationObserver(() => {});
  observer.observe(window.document.body, { attributes: true, subtree: true });
  const a = window.document.getElementById("a");
  for (let i = 0; i < 3; i++) {
    a.setAttribute("data-n", String(i));
    await new Promise(setImmediate);
  }
  await new Promise((resolve) => window.requestAnimationFrame(resolve));
  a.focus();
  const sample = window.__rekindleObserverSample();
  assert.equal(sample.mutation, 3);
  assert.equal(sample.frames, 1);
  assert.equal(sample.longTasks, null);
  assert.ok(
    sample.sites.some((site) => /^mutation \S+ x3$/.test(site)),
    sample.sites.join()
  );
  // Counts only: the attribute values never reach the sample.
  assert.doesNotMatch(JSON.stringify(sample), /data-n/);
  const next = window.__rekindleObserverSample();
  assert.deepEqual([next.mutation, next.frames, next.sites.length], [0, 0, 0]);
});
