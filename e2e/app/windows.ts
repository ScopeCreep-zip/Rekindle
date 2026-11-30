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

export interface Size {
  width: number;
  height: number;
}

export interface WindowCase {
  name: string;
  min: Size;
  def: Size;
  max?: Size;
  /** Containers whose declared gaps must sit on the spacing grid. */
  spacing: string[];
  /** Under a skin's tree, which draws none of the app's bars: the containers
   *  the app itself draws inside the tree, in place of `spacing`. */
  treeSpacing?: string[];
  /** More such containers, rendered only when the window has data. */
  spacingWithData?: string[];
  /** Content panes, rendered when the window has data, that must never scroll sideways. */
  panes?: string[];
  /** Elements this window overlaps on purpose, exempt from the overlap check only (`GeometryOptions.overlapAllow`). */
  overlapAllow?: string[];
}

const SETTINGS_SIZES = { def: { width: 500, height: 550 }, min: { width: 420, height: 450 } };

export const LOGIN: WindowCase = {
  name: "login",
  def: { width: 380, height: 480 },
  min: { width: 340, height: 440 },
  spacing: [".xfire-titlebar"],
};

export const BUDDY_LIST: WindowCase = {
  name: "buddy-list",
  def: { width: 320, height: 650 },
  min: { width: 300, height: 500 },
  max: { width: 400, height: 900 },
  spacing: [".xfire-titlebar", ".status-bar", ".menu-bar"],
  treeSpacing: [".skin-tree-view-content"],
  spacingWithData: [".buddy-group-header"],
  panes: [".buddy-list"],
  // The bell's count badge sits on the glyph's corner by design (lead
  // decision O1, 2026-11-19); its row, clipping and text are still checked.
  overlapAllow: [".notification-badge"],
};

/** The buddy list on its Communities tab: no friend groups, so no group headers. */
export const BUDDY_LIST_COMMUNITIES: WindowCase = {
  ...BUDDY_LIST,
  name: "buddy-list-communities",
  spacingWithData: [],
};

/**
 * Settings → Profile (plan E7.2 game time). Settings opens on this tab
 * (SettingsWindow.tsx `getInitialTab`), so it is also E7.12's "settings"
 * case.
 */
export const SETTINGS_PROFILE: WindowCase = {
  name: "settings-profile",
  ...SETTINGS_SIZES,
  spacing: [".xfire-titlebar", ".form-tabs"],
  panes: [".settings-content"],
};

/** Settings → Privacy (plan E7.1): the quick wipe's fields and buttons beside the switches. */
export const SETTINGS_PRIVACY: WindowCase = {
  name: "settings-privacy",
  ...SETTINGS_SIZES,
  spacing: [".xfire-titlebar", ".form-tabs", ".form-field-row"],
  panes: [".settings-content"],
};

/** Settings → Appearance (plan E7.7.2): the skin list. */
export const SETTINGS_APPEARANCE: WindowCase = {
  name: "settings-appearance",
  ...SETTINGS_SIZES,
  spacing: [".xfire-titlebar", ".form-tabs"],
  spacingWithData: [".skin-list"],
};

export const CHAT_DM: WindowCase = {
  name: "chat-dm",
  def: { width: 480, height: 550 },
  min: { width: 380, height: 400 },
  spacing: [".xfire-titlebar", ".message-input-wrapper", ".message-input-shell"],
  panes: [".chat-message-area"],
};

export const CHAT_GROUP: WindowCase = {
  name: "chat-group",
  def: { width: 480, height: 550 },
  min: { width: 380, height: 400 },
  spacing: [
    ".xfire-titlebar",
    ".group-chat-header",
    ".group-chat-members",
    ".message-input-wrapper",
  ],
  panes: [".chat-message-area"],
};

export const CALL: WindowCase = {
  name: "call",
  def: { width: 420, height: 540 },
  min: { width: 360, height: 420 },
  spacing: [".xfire-titlebar", ".active-call-controls"],
};

export const PROFILE: WindowCase = {
  name: "profile",
  def: { width: 380, height: 500 },
  min: { width: 340, height: 420 },
  spacing: [".xfire-titlebar"],
};

export const COMMUNITY: WindowCase = {
  name: "community",
  def: { width: 900, height: 650 },
  min: { width: 750, height: 500 },
  spacing: [".xfire-titlebar", ".community-sidebar-header"],
  spacingWithData: [
    ".channel-list",
    ".member-list",
    ".member-list-header",
    ".community-channel-header",
  ],
  panes: [".chat-message-area", ".channel-list", ".member-list"],
};

/** Settings → Appearance with a built-in's credits panel open (plan E7.7.3d). */
export const SETTINGS_APPEARANCE_CREDITS: WindowCase = {
  ...SETTINGS_APPEARANCE,
  name: "settings-appearance-credits",
};

/**
 * The skin editor's own window (plan E7.7.5; `windows::open_skin_editor`'s
 * sizes), opened from Settings → Appearance → "Edit a skin…".
 */
export const SKIN_EDITOR: WindowCase = {
  name: "skin-editor",
  def: { width: 640, height: 620 },
  min: { width: 480, height: 480 },
  spacing: [".xfire-titlebar", ".skin-editor-bar"],
  spacingWithData: [".skin-editor-meta", ".skin-region-import", ".skin-pairs"],
};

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
 * undefined when the window lays no tree. The desktop holds the window to
 * it (`set_min_size`), but WebDriver's Set Window Rect goes below a
 * window's minimum on macOS, so a spec asks for it rather than trusting the
 * OS to refuse a smaller size.
 */
async function treeMinimum(b: Browser): Promise<Size | undefined> {
  return (await treeLimits(b))?.min;
}

/** A tree-laid window's served limits: its minimum, and its maximum on each axis that has one. */
export interface TreeLimits {
  min: Size;
  max: { width?: number; height?: number };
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
    if (!frame || !frame.querySelector(":is(.skin-tree, .skin-reflow)"))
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
    const frame = document.querySelector(".app-frame[data-skin-frame], .app-frame[data-skin-popup]");
    if (!frame) return false;
    const kind = frame.getAttribute("data-skin-frame");
    const popup = frame.getAttribute("data-skin-popup");
    const w = window as unknown as { __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> } };
    type Shell = { window: string; popup?: { name: string } };
    const done = (await w.__TAURI_INTERNALS__.invoke("get_skin", { id: null })) as { value: { shells?: Shell[] } };
    return (done.value.shells ?? []).some((s) => (popup ? s.popup?.name === popup : s.window === kind && !s.popup));
  })) as boolean;
}

/**
 * Lay the window `b` is in authored (ADR 0024) before a check of the
 * skin's authored geometry: grow it to at least the served minimum, from
 * its current size, and wait until it lays its skin authored. On native
 * Wayland the window cannot resize itself (xdg-shell): it stays as opened,
 * and the answer says whether that size lays the skin authored, so the
 * caller skips its authored checks when it does not.
 */
export async function layAuthored(b: Browser, why: string): Promise<boolean> {
  // A pack that serves no tree for this window (Total Chaos and StealthX lay
  // no chat window) leaves it the app's own rectangular layout, which ADR
  // 0024's modes do not touch: nothing to lay authored, and no other pack's
  // limits to size it by (Linux: Total Chaos's chat kept Combat's 605 px and
  // waited for an authored frame it never serves).
  if (!(await servesTree(b))) {
    console.log(`[layout] ${why}: the skin serves no tree for this window; it keeps the app's own layout`);
    return true;
  }
  if (nativeWayland(b)) {
    // Wait for the committed layout, whichever it is.
    await waitUntil(
      async () => (await skinLayoutOf(b)) !== undefined,
      WAIT_MS * 2,
      `${why}: the window laid no skin frame`
    );
    const mode = await skinLayoutOf(b);
    if (mode !== "authored")
      console.log(
        `[layout] ${why}: native Wayland keeps the window's size, which lays the skin ${mode}; authored checks skipped`
      );
    return mode === "authored";
  }
  const now = await innerSize(b);
  const want = await servedSize(b, now);
  if (want.width !== now.width || want.height !== now.height) await sizeWindow(b, want);
  await skinLayoutShown(b, "authored", why);
  return true;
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
  const min = await treeMinimum(b);
  return min
    ? { width: Math.max(size.width, min.width), height: Math.max(size.height, min.height) }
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

/** The spacing containers of `w` in a window with or without a skin tree (`treeSpacing` under one). */
export function spacingOf(w: WindowCase, tree: boolean, withData: boolean): string[] {
  return [
    ...(tree ? (w.treeSpacing ?? []) : w.spacing),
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

/**
 * Added to a resize that never lands when the app runs as a native Wayland
 * client: it cannot resize or place its own window (xdg-shell), so a spec
 * that sizes windows runs its app on X11 (`display: "x11"`, launcher.ts).
 * Nothing is added when the session's app already runs on X11 (XWayland):
 * there a refused size is the window's own minimum, not the protocol.
 */
function waylandHint(b: Browser): string {
  if (!nativeWayland(b)) return "";
  return ' (a Wayland session: a native Wayland client cannot resize its own window, xdg-shell; give this spec\'s config `display: "x11"`)';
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
  const caps =
    (b as unknown as { requestedCapabilities?: Record<string, unknown> }).requestedCapabilities ??
    {};
  // `rekindle:app` is consumed by the launcher; it keeps the display here.
  const display = caps[DISPLAY_CAPABILITY] as AppCapability["display"] | undefined;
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
export async function sizeWindow(b: Browser, size: Size): Promise<void> {
  await b.setWindowRect(OFF_SCREEN.x, OFF_SCREEN.y, size.width, size.height);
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
  if (dx !== 0 || dy !== 0)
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
        `the window's rect ${JSON.stringify(rect)}; asked again ${JSON.stringify({ width: size.width + dx, height: size.height + dy })}; ` +
        `served limits ${JSON.stringify(limits ?? "none (no tree)")})${waylandHint(b)}`
    );
  });
  // Every resize that landed, so a run's log shows its sweeps really resized.
  console.log(
    `[resize] viewport ${inner.width}x${inner.height} (asked ${size.width}x${size.height}, device-pixel ratio ${dpr})`
  );
  // Let layout and any ResizeObserver work land (E7.12 waited 300 ms after
  // its window's IPC settled; a window behind others renders no frames, so
  // a frame callback cannot be the signal).
  await sleep(300);
}

const OUT_DIR = path.join(import.meta.dirname, "out", "layout");

/**
 * The window `b` is in, at each of `w`'s sizes: a screenshot as evidence
 * (e2e/app/out/layout/) and the geometry checks as the pass/fail. Returns
 * findings keyed by size and check; `{}` when every size passes.
 */
export async function checkWindow(
  b: Browser,
  w: WindowCase,
  opts: { withData: boolean; allow?: string[] }
): Promise<Findings> {
  mkdirSync(OUT_DIR, { recursive: true });
  const found: Findings = {};
  const fits: [string, TreeFit][] = [];
  for (const [sizeName, size] of await sizesIn(b, w)) {
    await sizeWindow(b, size);
    await b.saveScreenshot(
      path.join(OUT_DIR, `${w.name}-${sizeName}-${opts.withData ? "data" : "empty"}.png`)
    );
    const fit = await treeFitIn(b, ".app-frame");
    if (fit) fits.push([`${sizeName} ${size.width}x${size.height}`, fit]);
    const findings = await checkGeometry(b, ".app-frame", {
      spacing: spacingOf(w, fit !== null, opts.withData),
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
