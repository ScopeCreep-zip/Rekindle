// SKC4c's real-app proof: a pack's tiles join at every window size. The
// importer chains a resize tile on a moving sibling's edge and paints
// stacked title rows once (Total Chaos declares one title row with a 1 px
// left outdent; the merged pack painted a second, un-outdented row). In
// every built-in pack the Host lists, the buddy list at its served minimum (squeezed
// below it, then the pack applied: the shell grows it to the minimum,
// window-fit) and resized larger:
//   1. its four 16 px edges agree with the shaper's own silhouette at that
//      size (cargo xtask skin-silhouette, silhouette.ts): no gap the CSS
//      leaves, no art outside the cut;
//   2. no row is painted twice: no displayed frame-layer tile
//      (`.skin-frame > i`) shares a band with a tile drawing an image a
//      painted tree node draws over an overlapping box (frames are served at
//      their content hash, so the same art is the same URL). The pre-fix
//      importer served Total Chaos's title row both as the tree's
//      `MainTitleBar` (OutdentLeft 1) and as three un-outdented frame tiles
//      52 px tall at x 0 (left cap, middle repeat, right cap; the middle and
//      right are the tree's own images, the left cap the uncropped one): a
//      1 px difference no pixel check holds reliably, and a serve-side error
//      the silhouette shares, so this structural check is the one that sees it.
//   3. no two painted skin nodes draw the same image at the same position
//      and size over overlapping boxes.

import { browser, expect } from "@wdio/globals";
import { switchTo, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY, openSettings, SETTINGS } from "../../../walk/nav.ts";
import { cropBox, doubledArt, frameRepeatsTreeArt, frameUnderBrand } from "../../art_faults.ts";
import { createIdentity, newUser, type User } from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { floorBelowMin } from "../../pack-roles.ts";
import { decodePng } from "../../png.ts";
import { compactFindings } from "../../reflow_faults.ts";
import { saveImage, shot } from "../../shots.ts";
import { disagreements, silhouette } from "../../silhouette.ts";
import { switchSize } from "../../skin-pack.ts";
import { switchMark, switchOutcome } from "../../switch_log.ts";
import { BUDDY_LIST } from "../../window_cases.ts";
import { nativeWayland, skinLayoutShown } from "../../windows.ts";

/**
 * Every built-in pack the Host ships, as its library lists it (`list_skins`):
 * the predicates are general, so the spec walks them all rather than a list of
 * the packs a fault was first seen in. `file` is the pack id the silhouette
 * tool reads (`builtin:<id>`).
 */
async function builtinPacks(): Promise<{ name: string; file: string }[]> {
  // The library is Settings' to read (`allow-list-skins` is granted to the
  // Settings window only, capabilities/app-settings.json): asked there.
  await openSettings(browser, "Appearance");
  await switchTo(browser, SETTINGS);
  const library = (await browser.execute(async () => {
    const { invoke } = (
      window as unknown as {
        __TAURI_INTERNALS__: {
          invoke(cmd: string): Promise<{ value: { skins: { id: string; name: string }[] } }>;
        };
      }
    ).__TAURI_INTERNALS__;
    return invoke("list_skins");
  })) as { value: { skins: { id: string; name: string }[] } };
  // A Host call answers `Done { value, undo }` (dto/command.rs).
  return library.value.skins
    .filter((s) => s.id.startsWith("builtin:"))
    .map((s) => ({ name: s.name, file: s.id.slice("builtin:".length) }));
}

/**
 * The limits the Host serves for `file`'s buddy list (`get_skin`'s Main shell,
 * logical px with the frame's outsets): the minimum below which native lays
 * it reflowed (ADR 0024), its floor (`SkinShell.floorWidth/floorHeight`: the
 * minimum itself where no smaller reflow fits every page) and the maximum of
 * its authored layout, or null when the pack lays no tree for it.
 */
async function servedLimits(file: string): Promise<{
  min: [number, number];
  floor: [number, number];
  max: [number | undefined, number | undefined];
} | null> {
  const shell = (await browser.execute(async (id: string) => {
    const { invoke } = (
      window as unknown as {
        __TAURI_INTERNALS__: {
          invoke(
            cmd: string,
            args: unknown
          ): Promise<{
            value: {
              shells?: {
                window: string;
                popup?: unknown;
                minWidth: number;
                minHeight: number;
                floorWidth: number;
                floorHeight: number;
                maxWidth?: number;
                maxHeight?: number;
              }[];
            };
          }>;
        };
      }
    ).__TAURI_INTERNALS__;
    const applied = await invoke("get_skin", { id });
    const main = (applied.value.shells ?? []).find(
      (s) => s.window === "main" && s.popup === undefined
    );
    return main
      ? {
          min: [main.minWidth, main.minHeight],
          floor: [main.floorWidth, main.floorHeight],
          max: [main.maxWidth, main.maxHeight],
        }
      : null;
  }, `builtin:${file}`)) as {
    min: [number, number];
    floor: [number, number];
    max: [number | undefined, number | undefined];
  } | null;
  return shell;
}

/** Whether `got` is `want` within the 2 px a fractional scale rounds to. */
function near(got: [number, number], want: [number, number]): boolean {
  return Math.abs(got[0] - want[0]) <= 2 && Math.abs(got[1] - want[1]) <= 2;
}

/** The buddy list's inner size, once it holds still for a second. */
async function settledSize(): Promise<[number, number]> {
  let last = "";
  let still = 0;
  let size: [number, number] = [0, 0];
  await waitUntil(
    async () => {
      size = (await browser.execute(() => [window.innerWidth, window.innerHeight])) as [
        number,
        number,
      ];
      const now = size.join("x");
      still = now === last ? still + 1 : 0;
      last = now;
      return still >= 4;
    },
    15_000,
    "the window never held its size"
  );
  return size;
}

/**
 * One pack at its current size: its edges against the shaper's silhouette, art
 * painted twice, frame tiles repeating tree art, and frame art under the
 * Rekindle mark (each mark's box saved as a shot); the faults found.
 */
async function checkSize(pack: { name: string; file: string }, label: string): Promise<string[]> {
  const [w, h] = await settledSize();
  const img = decodePng(Buffer.from(await browser.takeScreenshot(), "base64"));
  const scale = img.width / w;
  const cut = silhouette(pack.file, "main", w, h, Math.round(scale * 1000));
  const edge = Math.round(16 * scale);
  const off = disagreements(
    img,
    cut,
    [
      [0, edge],
      [img.width - edge, img.width],
    ],
    12,
    [
      [0, edge],
      [img.height - edge, img.height],
    ]
  );
  const doubled = await doubledArt();
  const twice = await frameRepeatsTreeArt();
  const brand = await frameUnderBrand();
  for (const m of brand.marks) {
    const crop = cropBox(img, m.box, scale);
    if (crop) saveImage(`${pack.file}-${label}-mark-${m.node}`, crop);
    else
      console.log(
        `[resize-tiles] ${pack.name} ${label}: the mark of ${m.node} lies outside the shot ${JSON.stringify(m.box)}`
      );
  }
  console.log(
    `[resize-tiles] ${pack.name} ${label} ${w}x${h}: edges drawn outside ${off.outsideDrawn}, clear inside ${off.insideClear} ${JSON.stringify(off.first)}; doubled art ${JSON.stringify(doubled)}; frame tiles repeating tree art ${JSON.stringify(twice)}`
  );
  console.log(
    `[resize-tiles] ${pack.name} ${label}: marks ${JSON.stringify(brand.marks.map((m) => m.node))}; frame under the mark ${JSON.stringify(brand.under)}`
  );
  await shot(`${pack.file}-${label}`);
  const faults: string[] = [];
  if (off.outsideDrawn + off.insideClear > 0)
    faults.push(`${pack.name} ${label}: edges ${off.outsideDrawn}/${off.insideClear}`);
  if (doubled.length > 0) faults.push(`${pack.name} ${label}: doubled ${doubled.join(", ")}`);
  if (twice.length > 0)
    faults.push(`${pack.name} ${label}: frame tiles repeat tree art: ${twice.join(", ")}`);
  if (brand.under.length > 0)
    faults.push(
      `${pack.name} ${label}: frame art under the Rekindle mark: ${brand.under.join(", ")}`
    );
  return faults;
}

/**
 * What a switch to `pack` got wrong about the window's size (ADR 0024): it
 * sizes the window to the pack's default. On native Wayland the switch's
 * logged read-back decides (`switch_log.ts`): a window that took the size
 * is held to the default, one that kept it (GTK 3 on a compositor marking
 * it tiled, COSMIC's default) to the size it had.
 */
async function switchFaults(
  pack: { name: string; file: string },
  at: {
    wayland: boolean;
    mark: number;
    squeezed: [number, number];
    afterApply: [number, number];
    limits: Awaited<ReturnType<typeof servedLimits>>;
  }
): Promise<string[]> {
  const { squeezed, afterApply, limits } = at;
  const outcome = at.wayland ? await switchOutcome("buddy-list", at.mark) : "sized";
  if (at.wayland) console.log(`[resize-tiles] ${pack.name}: native Wayland switch ${outcome}`);
  if (outcome === "kept") {
    return near(afterApply, squeezed)
      ? []
      : [
          `${pack.name}: the switch logged a kept size, but the window went from ${squeezed.join("x")} to ${afterApply.join("x")}`,
        ];
  }
  if (!limits || outcome !== "sized") return [];
  const want = switchSize(pack.file, "main", BUDDY_LIST.def, {
    min: { width: limits.min[0], height: limits.min[1] },
    max: { width: limits.max[0], height: limits.max[1] },
  });
  return near(afterApply, [want.width, want.height])
    ? []
    : [
        `${pack.name}: applying it left the window at ${afterApply.join("x")} (from ${squeezed.join("x")}); a skin switch sizes it to the pack's default ${want.width}x${want.height}`,
      ];
}

describe("a pack's tiles join at its minimum and when resized larger (SKC4c)", function () {
  this.timeout(2_700_000);
  const ada: User = { ...newUser("resize-tiles"), displayName: "Ada" };

  it("every built-in pack: edges match the silhouette and no art is painted twice, at both sizes", async () => {
    await createIdentity(browser, ada);
    const packs = await builtinPacks();
    console.log(
      `[resize-tiles] built-in packs (${packs.length}): ${packs.map((p) => p.file).join(", ")}`
    );
    expect(packs.length).toBeGreaterThan(0);
    const faults: string[] = [];
    // A pack counts as walked only once both sizes were measured: an empty or
    // short walk must fail, never pass with nothing checked.
    const walked: string[] = [];
    // Every apply in the walk is a skin switch (a switch sizes the window,
    // reapplying the active skin does not): the walk starts from the last
    // pack, so the first pack (the default, Symbiosis) is switched to too.
    const last = packs[packs.length - 1];
    if (packs.length > 1 && last) {
      const href = await applySkin(browser, ada, last.name);
      await switchTo(browser, BUDDY);
      await skinShown(browser, href);
    }
    for (const pack of packs) {
      try {
        // Squeezed below the pack's served minimum first, then the pack
        // applied: the switch sizes the window to the pack's default (ADR
        // 0024, `sizing.rs` `preferred`), from any size it held, so a pack that
        // was already active (no reapply) cannot pass for a size never laid.
        // Then the window is squeezed again and verified reflowed, set to the
        // served minimum and verified authored, and resized larger.
        await switchTo(browser, BUDDY);
        const wayland = nativeWayland(browser);
        if (!wayland) await browser.setWindowSize(200, 300);
        const squeezed = await settledSize();
        const mark = switchMark("buddy-list");
        // Settings stays open from builtinPacks: an apply never closes it (the
        // Host destroys only login, call and popup windows, windows/mod.rs), and
        // applySkin switches to it and selects Appearance itself. Reopening it
        // through the pack's menu failed for every pack after StealthX, which
        // has no File menu (Linux srt8): the walk never goes through a pack's chrome.
        const href = await applySkin(browser, ada, pack.name);
        await switchTo(browser, BUDDY);
        await skinShown(browser, href);
        const limits = await servedLimits(pack.file);
        const served = limits?.min ?? null;
        const afterApply = await settledSize();
        console.log(
          `[resize-tiles] ${pack.name}: served minimum ${served ? served.join("x") : "none (no tree)"}; squeezed ${squeezed.join("x")}; after apply ${afterApply.join("x")}`
        );
        faults.push(...(await switchFaults(pack, { wayland, mark, squeezed, afterApply, limits })));
        if (served && limits && !wayland) {
          await browser.setWindowSize(200, 300);
          // The Host serves a floor below the minimum where a reflow fits
          // every page there, and the minimum itself where none does
          // (ADR 0024: Simple X's buddy list): squeezed, the window lays
          // reflowed at that floor, or stays authored at its minimum and is
          // walked there like any authored size.
          const reflows = floorBelowMin({
            min: { width: served[0], height: served[1] },
            max: {},
            floor: { width: limits.floor[0], height: limits.floor[1] },
          });
          if (reflows) {
            await skinLayoutShown(browser, "reflowed", `${pack.name} below its minimum`);
          } else {
            const held = await settledSize();
            console.log(
              `[resize-tiles] ${pack.name}: floor is its minimum ${served.join("x")}; squeezed, it holds ${held.join("x")} authored`
            );
            await skinLayoutShown(browser, "authored", `${pack.name} squeezed to its floor`);
            faults.push(...(await checkSize(pack, "squeezed")));
          }
        }
        if (wayland) {
          // The negotiated compositor allocation: authored within the pack's served
          // extent, where its tiles are checked; reflowed outside it.
          const max = [
            limits?.max[0] ?? Number.POSITIVE_INFINITY,
            limits?.max[1] ?? Number.POSITIVE_INFINITY,
          ];
          const within =
            !served ||
            (afterApply[0] >= served[0] - 0.5 &&
              afterApply[1] >= served[1] - 0.5 &&
              afterApply[0] <= max[0] + 0.5 &&
              afterApply[1] <= max[1] + 0.5);
          const mode = within ? "authored" : "reflowed";
          await skinLayoutShown(
            browser,
            mode,
            `${pack.name} at the compositor's ${afterApply.join("x")}`
          );
          console.log(
            `[resize-tiles] ${pack.name}: native Wayland allocated ${afterApply.join("x")}; it lays the skin ${mode} (served minimum ${served ? served.join("x") : "none"})`
          );
          if (within) faults.push(...(await checkSize(pack, "opened")));
          else
            for (const f of await compactFindings(browser))
              faults.push(`${pack.name} reflowed at ${afterApply.join("x")}: ${f}`);
          walked.push(pack.file);
          console.log(`[resize-tiles] walked ${walked.length} of ${packs.length}: ${pack.file}`);
          continue;
        }
        const min: [number, number] = served ?? afterApply;
        await browser.setWindowSize(min[0], min[1]);
        const atMin = await settledSize();
        console.log(
          `[resize] ${pack.name}: asked ${min.join("x")} (its minimum), settled ${atMin.join("x")}`
        );
        if (!near(atMin, min))
          throw new Error(
            `the window did not take its minimum ${min.join("x")} (${atMin.join("x")})`
          );
        if (served) await skinLayoutShown(browser, "authored", `${pack.name} at its minimum`);
        faults.push(...(await checkSize(pack, "minimum")));
        // Larger, within the authored maximum (beyond it native lays the skin reflowed).
        const grow: [number, number] = [
          Math.min(min[0] + 160, limits?.max[0] ?? Number.POSITIVE_INFINITY),
          Math.min(min[1] + 120, limits?.max[1] ?? Number.POSITIVE_INFINITY),
        ];
        if (grow[0] === min[0] && grow[1] === min[1]) {
          console.log(`[resize-tiles] ${pack.name}: authored only at ${min.join("x")}, not grown`);
        } else {
          await browser.setWindowSize(grow[0], grow[1]);
          const larger = await settledSize();
          console.log(
            `[resize] ${pack.name}: asked ${grow.join("x")} (larger), settled ${larger.join("x")}`
          );
          if (larger[0] <= atMin[0] && larger[1] <= atMin[1])
            throw new Error(
              `the window did not grow from ${atMin.join("x")} (${larger.join("x")})`
            );
          faults.push(...(await checkSize(pack, "larger")));
        }
        walked.push(pack.file);
        console.log(`[resize-tiles] walked ${walked.length} of ${packs.length}: ${pack.file}`);
      } catch (e) {
        faults.push(
          `${pack.file}: not walked: ${(e instanceof Error ? e.message : String(e)).split("\n")[0]}`
        );
      }
    }
    console.log(`[resize-tiles] walked ${walked.length} of ${packs.length}: ${walked.join(", ")}`);
    expect(faults).toEqual([]);
    expect(walked).toEqual(packs.map((p) => p.file));
  });
});
