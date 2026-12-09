import { readFileSync } from "node:fs";

/** Read literals at native sinks, requiring review if any become computed. */
function nativeText(source: string, calls: RegExp): string[] {
  return [...source.matchAll(calls)].map((call) => {
    const text = /^\s*(?:Some\(\s*)?"([^"]+)"/.exec(source.slice(call.index + call[0].length));
    if (!text) throw new Error("native branding check needs a reader for a computed label");
    return text[1];
  });
}

/** Read the native tray's construction and tooltip updates. */
export function trayLabels(
  source = readFileSync(new URL("../../src-tauri/src/tray.rs", import.meta.url), "utf8")
): string[] {
  const setup = source.slice(0, source.indexOf("const TRAY_ID:"));
  const labels = nativeText(
    setup,
    /MenuItem::with_id\(\s*app,\s*"[^"]+",|Submenu::with_items\(\s*app,/g
  );
  const constructors = setup.match(/MenuItem::with_id\(|Submenu::with_items\(/g);
  if (!labels.length || labels.length !== constructors?.length)
    throw new Error("Could not read every native tray label");
  return [...labels, ...nativeText(source, /\.(?:set_)?tooltip\(/g)];
}

export function skinLoadDialogLabels(
  dialog = readFileSync(
    new URL("../../src-tauri/src/windows/skin_load.rs", import.meta.url),
    "utf8"
  ),
  copy = readFileSync(
    new URL("../../crates/rekindle-types/src/dto/skin_library.rs", import.meta.url),
    "utf8"
  )
): string[] {
  const message = /pub const LOAD_TIMEOUT_MESSAGE: &'static str\s*=\s*"([^"]+)"/.exec(copy);
  if (!message) throw new Error("native skin-load dialog copy is missing");
  const labels = nativeText(dialog, /\.(?:title|add_button)\(|MessageDialogButtons::OkCustom\(/g);
  if (labels.length < 2) throw new Error("native skin-load dialogs are missing");
  // Both platform paths use the Host's message. Treat any literal or
  // new expression at those sinks as copy that also needs inspection.
  const messages = nativeText(
    dialog.replaceAll("SkinApplyFailure::LOAD_TIMEOUT_MESSAGE", JSON.stringify(message[1])),
    /\.(?:message|text)\(/g
  );
  if (messages.length !== 2) throw new Error("native skin-load dialog messages are missing");
  return [...labels, ...messages];
}
