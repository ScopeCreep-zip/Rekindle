// Plan item 15c: the clickables walk over one window in each layout it can
// lay (authored, then reflowed below its skin's served minimum), and over
// every pack popup and info view its launchers open. Shared by the solo and
// peers specs.

import type { Browser } from "webdriverio";
import { NET_WAIT_MS, waitForHandle } from "../walk/helpers.ts";
import { newTally, report, type Scope, walkWindow } from "./clickables.ts";
import { type Clickable, readClickables, TARGET } from "./clickables_page.ts";
import {
  layAuthored,
  nativeWayland,
  servesTree,
  sizeWindow,
  skinLayoutShown,
  treeLimits,
} from "./windows.ts";

/** A comma list from the environment, to run a slice (`CLICKABLES_PACKS=onyx,alloy`); empty: all. */
export function slice(name: string): (value: string) => boolean {
  const list = (process.env[name] ?? "")
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
  return (value) => list.length === 0 || list.includes(value);
}

/** Walk every popup the window's launchers open, each in its own window. */
async function walkPopups(b: Browser, pack: string, window: string): Promise<string[]> {
  const home = await b.getWindowHandle();
  const failed: string[] = [];
  const launchers = ((await b.execute(readClickables, "")) as Clickable[]).filter((c) =>
    (c.action ?? "").startsWith("launchPopup")
  );
  console.log(
    `[clickables] ${pack}/${window}: ${launchers.length} popup launcher(s): ${JSON.stringify(launchers.map((l) => l.key))}`
  );
  for (const l of launchers) {
    const before = await b.getWindowHandles();
    const now = (await b.execute(readClickables, l.key)) as Clickable[];
    if (!now.some((c) => c.key === l.key)) continue;
    await (await b.$(`[${TARGET}]`)).click();
    const popup = await waitForHandle(
      b,
      (h) => h.startsWith("popup-") && !before.includes(h),
      NET_WAIT_MS
    ).catch(() => undefined);
    if (!popup) {
      failed.push(`${pack}/${window} ${l.key}: the launcher opened no popup window`);
      continue;
    }
    await b.switchToWindow(popup);
    // The popup branch serves no reflow plan (menu audit §1): authored only.
    const scope: Scope = {
      pack,
      window: `${window}-${popup.replace(/^popup-[^-]+-/, "popup:")}`,
      layout: "authored",
    };
    const t = await walkWindow(b, scope);
    failed.push(...report(`${scope.window} (${pack}, authored)`, t));
    await b.closeWindow().catch(() => undefined);
    await b.switchToWindow(home);
  }
  return failed;
}

/**
 * Walk the window `b` is in for `pack`: authored, then reflowed (where the
 * spec can size windows; native Wayland keeps the size it opened at, which
 * is logged), then its popups. `tree: false` for a window the skin lays no
 * tree for (Profile, Settings): one fixed layout. Answers every failure.
 */
export async function walkMatrix(
  b: Browser,
  pack: string,
  window: string,
  tree = true
): Promise<string[]> {
  const failed: string[] = [];
  const layouts = slice("CLICKABLES_LAYOUTS");
  if (!tree || !(await servesTree(b))) {
    const t = await walkWindow(b, { pack, window, layout: "fixed" });
    failed.push(...report(`${window} (${pack}, fixed)`, t));
    return failed;
  }
  if (layouts("authored")) {
    if (await layAuthored(b, `${pack} ${window} clickables`)) {
      const t = await walkWindow(b, { pack, window, layout: "authored" });
      failed.push(...report(`${window} (${pack}, authored)`, t));
    } else {
      console.log(
        `[clickables] ${pack}/${window}: this display keeps the window reflowed; authored is not reachable here`
      );
    }
    failed.push(...(await walkPopups(b, pack, window)));
  }
  if (layouts("reflowed")) {
    const limits = await treeLimits(b);
    if (nativeWayland(b) || !limits) {
      console.log(
        `[clickables] ${pack}/${window}: reflowed not laid (native Wayland keeps its size, or no served limits)`
      );
    } else {
      const size = {
        width: Math.min(220, limits.min.width - 1),
        height: Math.max(320, limits.min.height - 40),
      };
      await sizeWindow(b, size);
      await skinLayoutShown(b, "reflowed", `${pack} ${window} at ${size.width}x${size.height}`);
      const t = await walkWindow(b, { pack, window, layout: "reflowed" }, newTally());
      failed.push(...report(`${window} (${pack}, reflowed)`, t));
      // Back to authored for the next pack.
      await layAuthored(b, `${pack} ${window} after reflowed clickables`);
    }
  }
  return failed;
}
