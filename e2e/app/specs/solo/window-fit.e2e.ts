// ADR 0024 (dynamic skins) for the buddy list's size. A skin switch asks
// for the new pack's default size wherever the client chooses its own size
// (a floating window: X11, macOS, a floating native Wayland toplevel;
// `src-tauri` `windows/shape/sizing.rs`): the pack's `sizeHints` default,
// else the window kind's size, held within the pack's served limits. From
// then on the window's actual allocation is the truth: within the pack's
// served extent the skin lays authored; below its minimum or above its
// maximum, the same skin reflowed. A native Wayland window cannot be sized
// by the spec (xdg-shell), and a compositor that marks floating windows
// tiled (COSMIC's default) has GTK 3 keep the window's size: there each
// switch's logged request and read-back decide (`switch_log.ts`), the size
// exact where the window took it, the size kept where it kept it, and the
// layout always the one the actual allocation asks for; the user-resize
// steps need a size only the spec can set.
// (Before ADR 0024's amendment a switch kept the window's size; each of
// those cases is asserted here under the switch-size rule instead.)

import { browser, expect } from "@wdio/globals";
import { switchTo, WAIT_MS, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY, openSettings } from "../../../walk/nav.ts";
import { applySkin, createIdentity, newUser, skinShown, type User } from "../../journeys.ts";
import { defaultPack, widestBuddyList } from "../../pack-roles.ts";
import { compactFindings } from "../../reflow_faults.ts";
import { builtinPacks, switchSize } from "../../skin-pack.ts";
import { squeezedSize } from "../../squeeze.ts";
import { switchMark, switchOutcome } from "../../switch_log.ts";
import { BUDDY_LIST, type Size } from "../../window_cases.ts";
import {
  nativeWayland,
  servedMode,
  sizeWindow,
  skinLayoutShown,
  treeLimits,
} from "../../windows.ts";

/** The pack a new identity opens on (\`rekindle_skin::builtin::DEFAULT\`). */
const HOME = defaultPack().file;
/** The pack whose buddy list's authored minimum is widest: wider than the
 *  default pack's served maximum, so switching between the two moves the
 *  window across both limits. */
const WIDE = widestBuddyList().file;

const packName = (file: string): string => {
  const pack = builtinPacks().find((p) => p.file === file);
  if (!pack) throw new Error(`no built-in pack ${file}`);
  return pack.name;
};

/** The buddy list's viewport, the inner size a switch sets. */
async function viewport(): Promise<Size> {
  await switchTo(browser, BUDDY);
  return (await browser.execute(() => ({ width: innerWidth, height: innerHeight }))) as Size;
}

/**
 * The layout the buddy list must lay for its skin at its viewport (ADR
 * 0024): authored within the served extent, reflowed below the minimum or
 * above the maximum. Asserted, with the numbers in the reason.
 */
async function laysPerLimits(why: string): Promise<"authored" | "reflowed"> {
  const view = await viewport();
  const served = await servedMode(browser, view);
  if (!served) throw new Error(`${why}: the buddy list lays no skin tree`);
  const numbers = `viewport ${view.width}x${view.height}, ${served.why}`;
  console.log(`[fit] ${why}: ${numbers}`);
  await skinLayoutShown(browser, served.want, `${why} (${numbers})`);
  if (served.want === "reflowed") {
    expect(await compactFindings(browser)).toEqual([]);
  }
  return served.want;
}

/**
 * Switch the buddy list to the built-in `file` and wait until the window is
 * at the size the switch asks for that pack (`switchSize`); returns it. On
 * native Wayland the switch's logged read-back decides: the window took that
 * size exactly, or kept the size it had (GTK 3 on a compositor marking it
 * tiled); returns the size the window is at.
 */
async function switchPack(me: User, file: string): Promise<Size> {
  const before = await viewport();
  const mark = switchMark("buddy-list");
  const href = await applySkin(browser, me, packName(file));
  await switchTo(browser, BUDDY);
  await skinShown(browser, href);
  const limits = await treeLimits(browser);
  if (!limits) throw new Error(`${file} lays no tree in the buddy list`);
  const want = switchSize(file, "main", BUDDY_LIST.def, limits);
  if (nativeWayland(browser)) {
    const outcome = await switchOutcome("buddy-list", mark);
    const now = await viewport();
    console.log(
      `[fit] ${file}: switch ${outcome}, ${before.width}x${before.height} -> ${now.width}x${now.height}`
    );
    if (outcome === "sized") expect(now).toEqual(want);
    if (outcome === "kept") expect(now).toEqual(before);
    return now;
  }
  let got = await viewport();
  await waitUntil(
    async () => {
      got = await viewport();
      return got.width === want.width && got.height === want.height;
    },
    WAIT_MS,
    `${file}: the switch did not size the window to the pack's default ${want.width}x${want.height}`
  ).catch((e: unknown) => {
    throw new Error(
      `${e instanceof Error ? e.message : String(e)}; the window is ${got.width}x${got.height}`
    );
  });
  return want;
}

describe("a skin's window size (SK2-N4 fit)", function () {
  this.timeout(600_000);
  const me: User = newUser("winfit");

  before(async () => {
    await createIdentity(browser, me);
    await openSettings(browser, "Appearance");
  });

  it("a switch sizes the window to the pack's default; its actual size then decides authored or reflowed", async () => {
    if (nativeWayland(browser)) {
      // Each switch is asked and read back; the layout is the one the
      // window's actual size asks for (laysPerLimits), whichever outcome.
      // The identity opens on Symbiosis, so the first switch is away from it
      // (Linux skc41: applying the active skin is no switch, and logs none).
      for (const file of [WIDE, HOME, WIDE]) {
        await switchPack(me, file);
        await laysPerLimits(`${file} after its switch`);
      }
      const statusFit = await browser.execute(() => {
        const field = document.querySelector<HTMLInputElement>(".skin-reflow .skin-status-edit");
        if (
          !field ||
          field.value ||
          field === document.activeElement ||
          field.closest(".skin-status")?.querySelector('[role="alert"]')
        )
          return true;
        return field.size === Math.max(1, field.placeholder.length);
      });
      expect(statusFit).toBe(true);
      console.log("[fit] native Wayland: the user-resize steps need a size only the spec can set");
      return;
    }

    // Symbiosis first: its default (333 x 555), laid authored.
    await switchPack(me, HOME);
    expect(await laysPerLimits(`${HOME} at its default`)).toBe("authored");

    // Total Chaos lays a wider frame: the switch sizes the window to Total
    // Chaos's default, which lays it authored.
    await switchPack(me, WIDE);
    expect(await laysPerLimits(`${WIDE} at its default`)).toBe("authored");

    // Below its served minimum (a user's resize, no switch): reflowed; at
    // its minimum, authored again.
    const limits = await treeLimits(browser);
    if (!limits) throw new Error(`${WIDE} lays no tree in the buddy list`);
    await sizeWindow(browser, squeezedSize(limits));
    expect(await laysPerLimits(`${WIDE} below its minimum`)).toBe("reflowed");
    await sizeWindow(browser, limits.min);
    expect(await laysPerLimits(`${WIDE} at its minimum`)).toBe("authored");

    // That window is wider than Symbiosis's served maximum (its buddy list's
    // ceiling, rekindle_skin `shape::max_size`). The switch to Symbiosis sizes
    // it to Symbiosis's default, so it lays authored; a resize above the
    // maximum then lays it reflowed.
    await switchPack(me, HOME);
    expect(await laysPerLimits(`${HOME} switched to from a wider window`)).toBe("authored");
    const symbiosis = await treeLimits(browser);
    const max = symbiosis?.max.width;
    if (!symbiosis || max === undefined) throw new Error(`${HOME} serves no maximum width`);
    await sizeWindow(browser, { width: max + 60, height: symbiosis.min.height });
    expect(await laysPerLimits(`${HOME} above its maximum`)).toBe("reflowed");

    // Squeezed below its floor, the window is held at the floor
    // (`src-tauri` `windows/floor.rs`), where the skin lays reflowed; a
    // switch then sizes the window to the new pack's default, which lays
    // authored.
    const floor = squeezedSize(symbiosis);
    const below = { width: floor.width - 40, height: floor.height - 80 };
    await sizeWindow(browser, floor, below);
    expect(await laysPerLimits(`${HOME} squeezed below its floor`)).toBe("reflowed");
    const squeezed = await viewport();
    const want = await switchPack(me, WIDE);
    expect(await laysPerLimits(`${WIDE} switched to from a squeezed window`)).toBe("authored");
    expect(want).not.toEqual(squeezed);
  });
});
