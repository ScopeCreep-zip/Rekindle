// Plan E7.14 S4 (moved from E7.12's e2e/layout/windows.ts): the routed
// windows at the sizes the shell opens them (`src-tauri/src/windows/mod.rs`
// `size()`: default, minimum); the large size is half again the default,
// inside any maximum the shell sets (the buddy list's
// `max_inner_size(400, 900)`). Here the windows are the app's own: a spec
// opens one through the UI, then `checkWindow` sizes it and runs the
// geometry checks.

import { mkdirSync } from "node:fs";
import path from "node:path";
import type { Browser } from "webdriverio";
import { errorMessage } from "../../src/utils/error.ts";
import { sleep, WAIT_MS, waitUntil } from "../walk/helpers.ts";
import { checkGeometry, type Findings, treeFitIn } from "./geometry.ts";
import type { TreeFit } from "./geometry-page.ts";
import { type AppCapability, DISPLAY_CAPABILITY } from "./launcher.ts";
import { compactFindings } from "./reflow_faults.ts";
import type { Size, WindowCase } from "./window_cases.ts";
import { shotOf } from "./shots.ts";

export function sizes(w: WindowCase): [string, Size][] {
  const large = {
    width: Math.round(w.def.width * 1.5),
    height: Math.round(w.def.height * 1.5),
  };
  if (w.max) {
    large.width = Math.min(large.width, w.max.width);
    large.height = Math.min(large.height, w.max.height);
  }
  return [
    ["min", w.min],
    ["default", w.def],
    ["large", large],
  ];
}

/**
 * The minimum the Host serves the window's skin tree (plan SK4
 * `SkinShell.minWidth/minHeight`, the frame's outsets included), or
 * undefined when the window lays no tree. The window holds only its own
 * floor (`TreeLimits.floor`); below this minimum it lays the skin reflowed
 * (ADR 0024), so a spec that wants the authored layout asks for this size.
 */
async function treeMinimum(b: Browser): Promise<Size | undefined> {
  return (await treeLimits(b))?.min;
}

/** A tree-laid window's served limits: its minimum, its maximum on each axis that has one, and the window's own floor. */
export interface TreeLimits {
  min: Size;
  max: { width?: number; height?: number };
  /** The smallest size the desktop lets the window take while it wears its skin
   *  (`rekindle_skin::skin_tree::reflow_rows::pack_floor`, `SkinShell.floorWidth/floorHeight`):
   *  the size a spec squeezes a window to, never a literal. */
  floor: Size;
}

/**
 * The limits the Host serves the window's skin tree (`SkinShell.minWidth/
 * minHeight`, and `maxWidth/maxHeight` from `rekindle_skin::shape::max_size`,
 * the same rule the desktop holds the window to; absent on an axis with no
 * limit), or undefined when the window lays no tree.
 */
export async function treeLimits(b: Browser): Promise<TreeLimits | undefined> {
  type Got = TreeLimits | { none: true } | { error: string } | { rejected: unknown };
  const got = (await b.execute((): Promise<Got> => {
    // The window's skin frame in either layout (ADR 0024: `data-skin-frame`
    // always; `data-skin-window` only while authored).
    const frame = document.querySelector(
      ".app-frame[data-skin-frame], .app-frame[data-skin-popup]"
    );
    if (!frame?.querySelector(":is(.skin-tree, .skin-reflow)"))
      return Promise.resolve({ none: true });
    const kind = frame.getAttribute("data-skin-frame");
    const popup = frame.getAttribute("data-skin-popup");
    const w = window as unknown as {
      __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
    };
    return w.__TAURI_INTERNALS__.invoke("get_skin", { id: null }).then(
      (done): Got => {
        // A Host command answers `{ value, undo }` (ipc/invoke.ts hostInvoke).
        type Shell = {
          window: string;
          popup?: { name: string };
          minWidth: number;
          minHeight: number;
          floorWidth: number;
          floorHeight: number;
          maxWidth?: number;
          maxHeight?: number;
        };
        const shell = (done as { value: { shells?: Shell[] } }).value.shells?.find((s) =>
          popup ? s.popup?.name === popup : s.window === kind && !s.popup
        );
        return shell
          ? {
              min: { width: shell.minWidth, height: shell.minHeight },
              max: { width: shell.maxWidth, height: shell.maxHeight },
              floor: { width: shell.floorWidth, height: shell.floorHeight },
            }
          : { error: `no served shell for ${popup ?? kind ?? "this window"}` };
      },
      (e: unknown): Got => ({ rejected: e })
    );
  })) as Got;
  if ("rejected" in got) throw new Error(`get_skin failed: ${errorMessage(got.rejected)}`);
  if ("error" in got) throw new Error(got.error);
  return "none" in got ? undefined : got;
}

/**
 * Size the window `b` is in to `size`, raised on each axis to the minimum its
 * skin serves (`treeMinimum`). A window never goes below its pack's minimum
 * (the desktop sets it as the native min-size hint and the window manager
 * honours it), so restoring an app default narrower than the pack asks a
 * size the window cannot take. The size it was given is returned.
 */
/** Whether the shown skin serves a tree for the window `b` is in (its `get_skin` shells, by the frame's kind or popup). */
export async function servesTree(b: Browser): Promise<boolean> {
  return (await b.execute(async () => {
    const frame = document.querySelector(
      ".app-frame[data-skin-frame], .app-frame[data-skin-popup]"
    );
    if (!frame) return false;
    const kind = frame.getAttribute("data-skin-frame");
    const popup = frame.getAttribute("data-skin-popup");
    const w = window as unknown as {
      __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
    };
    type Shell = { window: string; popup?: { name: string } };
    const done = (await w.__TAURI_INTERNALS__.invoke("get_skin", { id: null })) as {
      value: { shells?: Shell[] };
    };
    return (done.value.shells ?? []).some((s) =>
      popup ? s.popup?.name === popup : s.window === kind && !s.popup
    );
  })) as boolean;
}

/**
 * Lay the window `b` is in authored (ADR 0024) before a check of the
 * skin's authored geometry: grow it to at least the served minimum, from
 * its current size, and wait until it lays its skin authored. On native
 * Wayland the window cannot resize itself (xdg-shell): it stays as opened,
 * and the answer says whether that size lays the skin authored. When it
 * lays reflowed, the reflowed layout is asserted here (the mode its size
 * asks for, and every compact check) before the caller leaves out its
 * authored checks.
 */
export async function layAuthored(b: Browser, why: string): Promise<boolean> {
  // A pack that serves no tree for this window (Total Chaos and StealthX lay
  // no chat window) leaves it the app's own rectangular layout, which ADR
  // 0024's modes do not touch: nothing to lay authored, and no other pack's
  // limits to size it by (Linux: Total Chaos's chat kept Combat's 605 px and
  // waited for an authored frame it never serves).
  if (!(await servesTree(b))) {
    console.log(
      `[layout] ${why}: the skin serves no tree for this window; it keeps the app's own layout`
    );
    return true;
  }
  if (nativeWayland(b)) {
    const { mode, size, served } = await settledLayout(b, why);
    // Never a silent pass: the size the window keeps must ask for the
    // layout it lays (ADR 0024), and the compact layout must pass its
    // checks, before the caller's authored checks are left out.
    if (!served || served.want !== mode)
      throw new Error(
        `${why}: ${size.width}x${size.height} lays ${mode}, but ${served?.why ?? "no tree"}`
      );
    if (mode === "authored") return true;
    const faults = await compactFindings(b);
    if (faults.length > 0)
      throw new Error(`${why}: the reflowed layout fails: ${faults.join("; ")}`);
    console.log(
      `[layout] ${why}: native Wayland keeps ${size.width}x${size.height}, which lays the skin reflowed (${served.why}); its compact checks passed`
    );
    return false;
  }
  const now = await innerSize(b);
  const want = await servedSize(b, now);
  if (want.width !== now.width || want.height !== now.height) await sizeWindow(b, want);
  await skinLayoutShown(b, "authored", why);
  return true;
}

/** One read of the window's committed layout and its viewport, in the same page task. */
async function layoutNow(b: Browser): Promise<{ mode: string | undefined; size: Size }> {
  return (await b.execute(() => ({
    mode:
      document.querySelector(".app-frame[data-skin-frame]")?.getAttribute("data-skin-layout") ??
      undefined,
    size: { width: window.innerWidth, height: window.innerHeight },
  }))) as { mode: string | undefined; size: Size };
}

/**
 * The window's layout once it has settled: its mode and viewport read
 * together, in one script, and the served limits read for that viewport,
 * until two reads 250 ms apart agree and the mode is the one the limits ask
 * for, or `WAIT_MS * 2` passes (then the last read, which the caller judges).
 * A skin switch commits the new sheet, then lays it out for a snapshot that
 * agrees with the viewport (`skin_layout.ts`: a disagreeing one shows
 * reflowed until a later snapshot agrees), so separate reads of the mode and
 * the size straddled that and failed Alloy's community authored at 788x701
 * (Linux #83 wl: "lays reflowed, but served min 788x658").
 */
async function settledLayout(
  b: Browser,
  why: string
): Promise<{
  mode: "authored" | "reflowed";
  size: Size;
  served: Awaited<ReturnType<typeof servedMode>>;
}> {
  const deadline = Date.now() + WAIT_MS * 2;
  let last = await layoutNow(b);
  for (;;) {
    await sleep(250);
    const now = await layoutNow(b);
    const steady =
      now.mode === last.mode &&
      now.size.width === last.size.width &&
      now.size.height === last.size.height;
    last = now;
    if (now.mode !== "authored" && now.mode !== "reflowed") {
      if (Date.now() >= deadline) throw new Error(`${why}: the window laid no skin frame`);
      continue;
    }
    const served = steady ? await servedMode(b, now.size) : undefined;
    // Read again after the limits: a layout that moved while they were read is not settled.
    const after = steady ? await layoutNow(b) : undefined;
    const held =
      after?.mode === now.mode &&
      after.size.width === now.size.width &&
      after.size.height === now.size.height;
    if ((held && served?.want === now.mode) || Date.now() >= deadline)
      return {
        mode: now.mode,
        size: now.size,
        served: held ? served : await servedMode(b, now.size),
      };
  }
}

/**
 * The layout the window `b` is in must lay at viewport `size` (ADR 0024):
 * authored within its skin's served extent, reflowed below the minimum or
 * above the maximum; with the numbers, for a log or a finding. Undefined in
 * a window with no skin tree.
 */
export async function servedMode(
  b: Browser,
  size: Size
): Promise<{ want: "authored" | "reflowed"; why: string } | undefined> {
  const limits = await treeLimits(b);
  if (!limits) return undefined;
  const { min, max } = limits;
  const within =
    size.width >= min.width &&
    size.height >= min.height &&
    size.width <= (max.width ?? Number.POSITIVE_INFINITY) &&
    size.height <= (max.height ?? Number.POSITIVE_INFINITY);
  const want = within ? "authored" : "reflowed";
  return {
    want,
    why: `served min ${min.width}x${min.height}, max ${max.width ?? "-"}x${max.height ?? "-"}: must lay ${want}`,
  };
}

export async function sizeWindowServed(b: Browser, size: Size): Promise<Size> {
  const want = await servedSize(b, size);
  await sizeWindow(b, want);
  return want;
}

/** `size` raised on each axis to the minimum the window's skin serves (`treeMinimum`). */
export async function servedSize(b: Browser, size: Size): Promise<Size> {
  const limits = await treeLimits(b);
  return limits
    ? {
        width: Math.max(size.width, limits.min.width, limits.floor.width),
        height: Math.max(size.height, limits.min.height, limits.floor.height),
      }
    : size;
}

/**
 * How the window `b` is in lays its skin now (ADR 0024): `authored` or
 * `reflowed`, as native serves it for the window's actual allocation (the
 * frame's `data-skin-layout`), or undefined in a window with no skin frame.
 */
export async function skinLayoutOf(b: Browser): Promise<"authored" | "reflowed" | undefined> {
  return (await b.execute(
    () =>
      document.querySelector(".app-frame[data-skin-frame]")?.getAttribute("data-skin-layout") ??
      undefined
  )) as "authored" | "reflowed" | undefined;
}

/** Wait until the window `b` is in lays its skin `mode`, with its tree for that mode in the DOM. */
export async function skinLayoutShown(
  b: Browser,
  mode: "authored" | "reflowed",
  why: string
): Promise<void> {
  const tree = mode === "reflowed" ? ".skin-reflow" : ".skin-tree";
  let now: string | undefined;
  await waitUntil(
    async () => {
      now = await skinLayoutOf(b);
      return (
        now === mode && (await (await b.$(`.app-frame[data-skin-frame] ${tree}`)).isExisting())
      );
    },
    WAIT_MS * 2,
    ""
  ).catch(() => {
    throw new Error(`${why}: the window lays its skin ${now ?? "with no frame"}, not ${mode}`);
  });
}

/**
 * `w`'s sizes for the window `b` is in: a tree-laid window is measured from
 * the minimum its skin serves upward (no axis below it; a size equal to an
 * earlier one is measured once), any other at its kind's sizes.
 */
export async function sizesIn(b: Browser, w: WindowCase): Promise<[string, Size][]> {
  const min = await treeMinimum(b);
  if (!min) return sizes(w);
  const out: [string, Size][] = [];
  for (const [name, s] of sizes(w)) {
    const size = { width: Math.max(s.width, min.width), height: Math.max(s.height, min.height) };
    if (!out.some(([, o]) => o.width === size.width && o.height === size.height))
      out.push([name, size]);
  }
  return out;
}

/**
 * The reflowed frame's own containers (ADR 0024, `ReflowLayout.tsx`), the
 * same in every window: under it the app's titlebar, status and menu bars
 * are never drawn (Linux skc46t: "spacing off the grid" matched nothing).
 */
const REFLOW_SPACING = [".skin-reflow-body", ".skin-reflow-titlebar", ".skin-reflow-section"];

/**
 * The spacing containers of `w` as its skin lays it: under a tree laid as
 * authored (`treeSpacing`), the reflowed frame's, else the app's own.
 */
export function spacingOf(
  w: WindowCase,
  layout: "authored" | "reflowed" | undefined,
  withData: boolean
): string[] {
  const own = layout === "reflowed" ? REFLOW_SPACING : w.spacing;
  return [
    ...(layout === "authored" ? (w.treeSpacing ?? []) : own),
    ...(withData ? (w.spacingWithData ?? []) : []),
  ];
}

/**
 * Whether a skin's tree grew with its window across `fits` (one per size):
 * the window's width and height beyond the tree's, and its height beyond
 * the views node's, stay the same, so content fills the window and its
 * foot stays down at every size. A finding per changed gap, else none.
 */
export function treeGrowth(fits: [string, TreeFit][]): string[] {
  const out: string[] = [];
  const first = fits[0];
  if (!first) return out;
  for (const [name, fit] of fits.slice(1)) {
    for (const key of ["gapWidth", "gapHeight", "viewsGapHeight"] as const) {
      if (fit[key] !== first[1][key])
        out.push(`${key} ${String(first[1][key])} at ${first[0]}, ${String(fit[key])} at ${name}`);
    }
  }
  return out;
}

async function innerSize(b: Browser): Promise<Size> {
  return b.execute(() => ({ width: window.innerWidth, height: window.innerHeight }));
}

/**
 * Where a checked window is placed: beyond any display (decision D-c). The
 * owner's real pointer otherwise rests over some test window and WebKit
 * applies its `:hover` (the community window's message action bar over the
 * timestamp, S4 full run 2026-11-19), which the driver's synthetic pointer
 * cannot clear. The windows are frameless (`decorations: false`), so macOS
 * keeps an off-screen origin (probe 2026-11-19: −3000,100 / −1000,−1000 /
 * 100,−3000 all kept, `:hover` empty, the screenshot intact). Far enough
 * negative to pass any display arranged left of or above the main one.
 * Wayland compositors place windows themselves, so there it is ignored.
 */
const OFF_SCREEN = { x: -16_000, y: -16_000 };

/** The display requested by the config, before any inherited platform defaults. */
export function requestedDisplay(b: Browser): AppCapability["display"] | undefined {
  const caps =
    (b as unknown as { requestedCapabilities?: Record<string, unknown> }).requestedCapabilities ??
    {};
  // `rekindle:app` is consumed by the launcher; it keeps the display here.
  return caps[DISPLAY_CAPABILITY] as AppCapability["display"] | undefined;
}

/**
 * Whether the session's app runs as a native Wayland client: it cannot
 * resize or place its own window (xdg-shell), so a spec skips its resize
 * sweeps there. The app is an X11 client when the session asked for `x11`
 * (`rekindle:display`, which sets `GDK_BACKEND=x11` in the app's
 * environment) or when the runner's own environment carries
 * `GDK_BACKEND=x11`, which the app inherits (walk/launch.ts spawns it with
 * the runner's environment). Reading the capability alone took such an X11
 * run for native Wayland, and skins-a11y audited the community window only
 * at its opened size (Linux on ce462eace).
 */
export function nativeWayland(b: Browser): boolean {
  const display = requestedDisplay(b);
  const native =
    process.platform === "linux" &&
    Boolean(process.env.WAYLAND_DISPLAY) &&
    process.env.GDK_BACKEND !== "x11" &&
    display !== "x11";
  // Once per worker (one spec file): whether this run resizes, and why, so
  // a run's log proves its resize sweeps ran (or names why they did not).
  if (!displayLogged) {
    displayLogged = true;
    console.log(
      `[display] ${native ? "native Wayland: resize sweeps skipped (xdg-shell)" : "windows resize"} (platform ${process.platform}, WAYLAND_DISPLAY ${process.env.WAYLAND_DISPLAY ? "set" : "unset"}, runner GDK_BACKEND ${process.env.GDK_BACKEND ?? "unset"}, rekindle:display ${display ?? "unset"})`
    );
  }
  return native;
}

let displayLogged = false;

/**
 * Give the current window the inner (CSS viewport) size `size`, off
 * screen. WebDriver's Set Window Rect sets the outer size, so the frame's
 * difference is read and added back; the resize lands asynchronously, so
 * it waits for the viewport.
 */
export async function sizeWindow(b: Browser, size: Size, clampRequest?: Size): Promise<void> {
  const requested = clampRequest ?? size;
  await b.setWindowRect(OFF_SCREEN.x, OFF_SCREEN.y, requested.width, requested.height);
  if (process.platform === "darwin") {
    const rect = await b.getWindowRect();
    if (rect.x !== OFF_SCREEN.x || rect.y !== OFF_SCREEN.y) {
      throw new Error(
        `the window stayed at ${rect.x},${rect.y}: off-screen placement (D-c) refused, so the real pointer can reach it`
      );
    }
  }
  // The correction for the window's chrome comes from a settled viewport:
  // the driver returns once the native size is set, but the page's
  // innerWidth/innerHeight can trail by a layout, and a stale read added a
  // pixel the window then kept (a correction from 657 asks for 659).
  let inner = await innerSize(b);
  for (let i = 0; i < 20; i++) {
    await sleep(50);
    const again = await innerSize(b);
    if (again.width === inner.width && again.height === inner.height) break;
    inner = again;
  }
  const dx = size.width - inner.width;
  const dy = size.height - inner.height;
  // A clamp check must observe the original request, never retry at the
  // expected size and accidentally hide a missing clamp.
  if (!clampRequest && (dx !== 0 || dy !== 0))
    await b.setWindowRect(OFF_SCREEN.x, OFF_SCREEN.y, size.width + dx, size.height + dy);
  const dpr = (await b.execute(() => window.devicePixelRatio)) as number;
  await waitUntil(
    async () => {
      inner = await innerSize(b);
      return inner.width === size.width && inner.height === size.height;
    },
    WAIT_MS,
    ""
  ).catch(async () => {
    // Where a refused size stops (Linux on 400e3417f: Alloy's served
    // community minimum 658 held at 659 at scale 1): the window's own rect
    // as the driver reads it (tao's outer size), the page's viewport, the
    // correction applied, and the limits the skin serves this window.
    const rect = await b.getWindowRect().catch(() => undefined);
    const limits = await treeLimits(b).catch((e: unknown) => String(e));
    throw new Error(
      `window viewport stayed ${JSON.stringify(inner)}, wanted ${JSON.stringify(size)} (device-pixel ratio ${dpr}; ` +
        `the window's rect ${JSON.stringify(rect)}; requested ${JSON.stringify(requested)}; ` +
        `served limits ${JSON.stringify(limits ?? "none (no tree)")})`
    );
  });
  // Every resize that landed, so a run's log shows its sweeps really resized.
  console.log(
    `[resize] viewport ${inner.width}x${inner.height} (asked ${requested.width}x${requested.height}, device-pixel ratio ${dpr})`
  );
  // Let layout and any ResizeObserver work land (E7.12 waited 300 ms after
  // its window's IPC settled; a window behind others renders no frames, so
  // a frame callback cannot be the signal).
  await sleep(300);
}

const OUT_DIR = path.join(import.meta.dirname, "out", "layout");

/**
 * The window `b` is in, at each of `w`'s sizes: a screenshot as evidence
 * (e2e/app/out/layout/, and the test's own shots folder, named by window,
 * `pack` when given, and size: a window the test closes afterwards has no
 * end-of-test shot) and the geometry checks as the pass/fail. Returns
 * findings keyed by size and check; `{}` when every size passes.
 */
export async function checkWindow(
  b: Browser,
  w: WindowCase,
  opts: { withData: boolean; allow?: string[]; pack?: string }
): Promise<Findings> {
  mkdirSync(OUT_DIR, { recursive: true });
  const found: Findings = {};
  const fits: [string, TreeFit][] = [];
  for (const [sizeName, size] of await sizesIn(b, w)) {
    await sizeWindow(b, size);
    await b.saveScreenshot(
      path.join(OUT_DIR, `${w.name}-${sizeName}-${opts.withData ? "data" : "empty"}.png`)
    );
    await shotOf(
      b,
      [w.name, opts.pack, sizeName, opts.withData ? "data" : "empty"].filter(Boolean).join("-")
    );
    const fit = await treeFitIn(b, ".app-frame");
    if (fit) fits.push([`${sizeName} ${size.width}x${size.height}`, fit]);
    const findings = await checkGeometry(b, ".app-frame", {
      spacing: spacingOf(w, fit ? "authored" : await skinLayoutOf(b), opts.withData),
      panes: opts.withData ? (w.panes ?? []) : [],
      allow: opts.allow,
      overlapAllow: w.overlapAllow,
    });
    for (const [check, value] of Object.entries(findings))
      found[`${sizeName} ${size.width}x${size.height}: ${check}`] = value;
  }
  const growth = treeGrowth(fits);
  if (growth.length > 0) found["tree does not grow with the window"] = growth;
  return found;
}
