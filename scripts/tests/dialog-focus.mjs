import assert from "node:assert/strict";
import { test } from "node:test";
import { JSDOM } from "jsdom";
import { focusMountedDialog } from "../../src/utils/dialog_focus.ts";

test("a dialog takes focus and restores the original trigger after its menu item disappears", async (t) => {
  const { window } = new JSDOM(`
    <button id="trigger">Tools</button>
    <button id="item">Keyboard shortcuts</button>
    <div role="dialog" tabindex="-1"></div>
  `);
  t.after(() => window.close());
  const { document } = window;
  const trigger = document.querySelector("#trigger");
  const item = document.querySelector("#item");
  const dialog = document.querySelector('[role="dialog"]');
  item.focus();
  const close = focusMountedDialog(dialog, trigger);
  item.remove();
  await Promise.resolve();
  assert.equal(document.activeElement, dialog);
  close();
  dialog.remove();
  await Promise.resolve();
  assert.equal(document.activeElement, trigger);
});

test("a dialog restores the focused member row without overriding focus in a successor", async (t) => {
  const { window } = new JSDOM(`
    <button data-pseudonym="member">Member</button>
    <div role="dialog" tabindex="-1"><input type="search"></div>
    <button id="successor">Continue</button>
  `);
  t.after(() => window.close());
  const { document } = window;
  const row = document.querySelector("[data-pseudonym]");
  const dialog = document.querySelector('[role="dialog"]');
  const search = dialog.querySelector("input");
  const successor = document.querySelector("#successor");
  row.focus();
  let close = focusMountedDialog(dialog);
  search.focus();
  await Promise.resolve();
  assert.equal(document.activeElement, search);
  close();
  await Promise.resolve();
  assert.equal(document.activeElement, row);

  close = focusMountedDialog(dialog);
  await Promise.resolve();
  close();
  successor.focus();
  await Promise.resolve();
  assert.equal(document.activeElement, successor);
});
