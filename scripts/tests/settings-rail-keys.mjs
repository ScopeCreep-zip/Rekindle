import assert from "node:assert/strict";
import { test } from "node:test";
import { JSDOM } from "jsdom";
import { createRoot } from "solid-js";
import { rovingList } from "../../src/utils/roving_list.ts";
import { settingsTabSelection } from "../../src/windows/settings_tab_selection.ts";

test("vertical rail keys wrap and keep focus, selection and the tab stop together", async (t) => {
  const { window } = new JSDOM(`
    <div role="tablist">
      <button role="tab" id="profile">Profile</button>
      <button role="tab" id="application">Application</button>
      <button role="tab" id="appearance">Appearance</button>
      <button role="tab" id="about">About</button>
    </div>
  `);
  globalThis.Element = window.Element;
  globalThis.MutationObserver = window.MutationObserver;
  const { document } = window;
  const rail = document.querySelector('[role="tablist"]');
  const tabs = [...rail.querySelectorAll('[role="tab"]')];
  let active;
  let revision = 1;
  const selection = settingsTabSelection(
    async (tab) => ({ tab, revision: ++revision }),
    ({ tab }) => {
      active = tab;
      for (const button of tabs) button.setAttribute("aria-selected", String(button.id === tab));
    }
  );
  for (const tab of tabs) {
    tab.addEventListener("focus", () => {
      if (tab.id !== active) void selection.choose(tab.id);
    });
  }
  selection.receive({ tab: "profile", revision });
  const dispose = createRoot((dispose) => {
    rovingList('[role="tab"]', { orientation: "vertical", preferSelected: true, wrap: true })(rail);
    return dispose;
  });
  t.after(() => {
    dispose();
    window.close();
    delete globalThis.Element;
    delete globalThis.MutationObserver;
  });
  tabs[0].focus();

  for (const [key, expected] of [
    ["ArrowUp", "about"],
    ["ArrowDown", "profile"],
    ["ArrowDown", "application"],
    ["ArrowUp", "profile"],
    ["End", "about"],
    ["Home", "profile"],
  ]) {
    const event = new window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
    document.activeElement.dispatchEvent(event);
    assert.equal(event.defaultPrevented, true, key);
    assert.equal(document.activeElement.id, expected, key);
    assert.equal(active, expected, key);
    await Promise.resolve();
    assert.deepEqual(tabs.filter((tab) => tab.tabIndex === 0).map((tab) => tab.id), [expected], key);
  }
});
