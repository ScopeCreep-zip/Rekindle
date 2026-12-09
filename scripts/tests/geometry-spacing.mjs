import assert from "node:assert/strict";
import { test } from "node:test";
import { JSDOM } from "jsdom";
import { spacingOffScale } from "../../e2e/app/geometry-page.ts";

test("spacing follows the current layout and reports missing containers within it", (t) => {
  const { window } = new JSDOM('<html style="--layout-grid: 2px"><body><main></main></body></html>', {
    runScripts: "outside-only",
  });
  t.after(() => window.close());
  window.HTMLElement.prototype.getBoundingClientRect = function () {
    return { width: Number.parseFloat(this.style.width) };
  };
  const root = window.document.querySelector("main");
  const measure = window.eval(`(${spacingOffScale.toString()})`);
  const spacing = {
    authored: [".community-sidebar-header"],
    reflowed: [".skin-reflow-body"],
    unframed: [".xfire-titlebar"],
  };

  root.setAttribute("data-skin-layout", "reflowed");
  root.innerHTML = '<div class="skin-reflow-body" style="row-gap: 4px"></div>';
  assert.deepEqual(Array.from(measure(root, spacing)), []);

  root.setAttribute("data-skin-layout", "authored");
  root.innerHTML = '<div class="community-sidebar-header" style="column-gap: 4px"></div>';
  assert.deepEqual(Array.from(measure(root, spacing)), []);
  root.replaceChildren();
  assert.deepEqual(Array.from(measure(root, spacing)), [".community-sidebar-header matches nothing"]);

  root.removeAttribute("data-skin-layout");
  root.innerHTML = '<div class="xfire-titlebar" style="row-gap: 3px"></div>';
  assert.deepEqual(Array.from(measure(root, spacing)), [".xfire-titlebar row-gap 3px"]);
});
