import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { skinLoadDialogLabels, trayLabels } from "./brand_native.ts";

test("tray tooltip updates and native skin-load captions are checked", () => {
  const tray = readFileSync(new URL("../../src-tauri/src/tray.rs", import.meta.url), "utf8");
  assert.ok(trayLabels(tray).includes("Rekindle"));
  assert.ok(trayLabels(`${tray}\ntray.set_tooltip(Some("Xfire"));`).includes("Xfire"));
  assert.throws(() => trayLabels(`${tray}\ntray.set_tooltip(Some(label));`));

  const dialog = readFileSync(
    new URL("../../src-tauri/src/windows/skin_load.rs", import.meta.url),
    "utf8"
  );
  assert.ok(skinLoadDialogLabels(dialog).includes("Skin load failed"));
  assert.ok(skinLoadDialogLabels(dialog).some((label) => label.startsWith("Rekindle")));
  const mutated = dialog.replace('.title("Skin load failed")', '.title("Xfire")');
  assert.ok(skinLoadDialogLabels(mutated).includes("Xfire"));
});
