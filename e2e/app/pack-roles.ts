// Packs chosen by role, never by name (e2e parity rule): a spec about a
// property walks the built-ins in the app's order (skin-pack.ts
// `builtinPacks`) and wears the first whose served data has that property.

import type { Browser } from "webdriverio";
import { openSettings, SETTINGS } from "../walk/nav.ts";
import { applySkin, skinShown } from "./journeys_skins.ts";
import { builtinPacks, type SkinPack } from "./skin-pack.ts";
import type { User } from "./user.ts";
import { type TreeLimits, treeLimits } from "./windows.ts";

/**
 * The reflow role: the window's served floor (`SkinShell.floorWidth/
 * floorHeight`, `pack_floor`) is below its served minimum on some axis, so
 * squeezed to the floor the window lays the skin reflowed (ADR 0024). Where
 * the floor is the minimum, the pack's reflow is not usable smaller and the
 * window lays authored at its floor.
 */
export function floorBelowMin(limits: TreeLimits): boolean {
  return limits.floor.width < limits.min.width || limits.floor.height < limits.min.height;
}

/**
 * Wear the first built-in, in the app's order, whose served limits in the
 * window `handle` satisfy `role` (by default `floorBelowMin`): each is
 * chosen in Settings (`applySkin`), then read from that window's own served
 * shell once it shows it (`treeLimits`). Leaves `b` in that window wearing
 * the pack; fails naming `where`, `roleName` and every pack's limits when no
 * built-in has the role.
 */
export async function wearFirstBuiltin(
  b: Browser,
  user: User,
  handle: string,
  where: string,
  role: (limits: TreeLimits) => boolean = floorBelowMin,
  roleName = "a served floor below its served minimum"
): Promise<{ pack: SkinPack; limits: TreeLimits }> {
  const seen: string[] = [];
  // `applySkin` chooses in an open Settings window. A spec that has not
  // opened Settings (reflow-fit's wide community case) waited 10 s for a
  // Settings handle that never came (Linux #83 x11); open it first, once.
  if (!(await b.getWindowHandles()).includes(SETTINGS)) await openSettings(b, "Appearance");
  for (const pack of builtinPacks()) {
    const href = await applySkin(b, user, pack.name);
    await b.switchToWindow(handle);
    await skinShown(b, href);
    const limits = await treeLimits(b);
    if (!limits) throw new Error(`${where}: ${pack.name} lays no skin tree`);
    const read = `${pack.name} floor ${limits.floor.width}x${limits.floor.height}, min ${limits.min.width}x${limits.min.height}`;
    console.log(`[pack-roles] ${where}: ${read}`);
    if (role(limits)) return { pack, limits };
    seen.push(read);
  }
  throw new Error(`${where}: no built-in serves ${roleName} (${seen.join("; ")})`);
}

// Plan E7.14 (E2E parity): the built-in packs a spec checks, chosen by what
// each pack declares, never by its name. Every predicate here reads the
// shipped package (crates/rekindle-skin/builtin/<id>.rkskin, the importer's
// output) or the app's own source, so a pack added, re-imported or removed
// changes which specs run on it with no spec edit, and `cargo xtask
// check-e2e-parity` fails any spec that lists packs by hand instead.

import { readFileSync } from "node:fs";
import path from "node:path";
import { ACCESSIBLE_VARIANT, BUILTIN_DIR, members } from "./skin-pack.ts";

/** A pack window as its manifest lays it: the tree and the sizes the importer read. */
interface PackWindow {
  tree?: unknown;
  minWidth?: number;
  sizeHints?: { defaultWidth?: number; defaultHeight?: number };
  /** The window's pack popups, by name, each with its own tree. */
  popups?: Record<string, PackWindow>;
}

/** A skinned window's name in a pack manifest (`windows.main` is the buddy list). */
export type PackWindowName = "main" | "chat";

const manifests = new Map<string, { windows?: Record<string, PackWindow> }>();

function manifestOf(file: string): { windows?: Record<string, PackWindow> } {
  const cached = manifests.get(file);
  if (cached) return cached;
  const entry = `${file}.rkskin`;
  const bytes = members(readFileSync(path.join(BUILTIN_DIR, entry)), entry).get("manifest.json");
  if (!bytes) throw new Error(`${entry}: no manifest.json`);
  const manifest = JSON.parse(bytes.toString("utf8")) as { windows?: Record<string, PackWindow> };
  manifests.set(file, manifest);
  return manifest;
}

interface TreeNode {
  id?: string;
  role?: { kind?: string; key?: string };
  triggers?: { run?: { kind?: string; arg?: unknown } }[];
  children?: TreeNode[];
}

/** Every node of `tree` (a manifest window's `tree`), depth first. */
function nodesOf(tree: unknown): TreeNode[] {
  const out: TreeNode[] = [];
  const walk = (n: unknown): void => {
    if (Array.isArray(n)) {
      for (const c of n) walk(c);
    } else if (n !== null && typeof n === "object") {
      const node = n as TreeNode & Record<string, unknown>;
      if (typeof node.id === "string") out.push(node);
      for (const v of Object.values(node)) walk(v);
    }
  };
  walk(tree);
  return out;
}

/** A node's role as the Host serves it on `data-skin-role` (`buttonRow:servers`, `statusList`). */
function roleOf(n: TreeNode): string {
  const kind = n.role?.kind ?? "";
  return n.role?.key ? `${kind}:${n.role.key}` : kind;
}

function windowNodes(file: string, window: PackWindowName): TreeNode[] {
  return nodesOf(manifestOf(file).windows?.[window]?.tree);
}

/** The pack's own file for a served pack (the accessible variant re-lays Symbiosis). */
function sourceFile(file: string): string {
  return file === ACCESSIBLE_VARIANT.file ? ACCESSIBLE_VARIANT.after : file;
}

/** Every built-in package the app ships, in its order (the served accessible re-lay aside: it has no package of its own). */
export function shippedPacks(): SkinPack[] {
  return builtinPacks().filter((p) => p.file !== ACCESSIBLE_VARIANT.file);
}

/** The shipped packs `role` holds for. */
export function packsWhere(role: (file: string) => boolean): SkinPack[] {
  return shippedPacks().filter((p) => role(p.file));
}

/** Whether the pack lays its own `window` (Total Chaos lays no chat window). */
export function laysWindow(file: string, window: PackWindowName): boolean {
  return manifestOf(sourceFile(file)).windows?.[window]?.tree !== undefined;
}

/** Whether a node of the pack's `window` serves `role` (`windowButton:close`, `statusText`). */
export function hasRole(file: string, window: PackWindowName, role: string): boolean {
  return windowNodes(sourceFile(file), window).some((n) => roleOf(n) === role);
}

/** The ids of the pack's `window` nodes serving `role` (`menuBar`), in tree order. */
export function roleNodes(file: string, window: PackWindowName, role: string): string[] {
  return windowNodes(sourceFile(file), window)
    .filter((n) => roleOf(n) === role)
    .map((n) => n.id ?? "");
}

/** The ids of the nodes serving `role` inside the pack's `window` nodes serving `inside` (`menuTitle` in `menuBar`). */
export function roleNodesWithin(
  file: string,
  window: PackWindowName,
  role: string,
  inside: string
): string[] {
  return windowNodes(sourceFile(file), window)
    .filter((n) => roleOf(n) === inside)
    .flatMap((bar) => nodesOf(bar.children))
    .filter((n) => roleOf(n) === role)
    .map((n) => n.id ?? "");
}

/** Whether a press in the pack's `window` opens the engine menu `menu` (`file`, `status`). */
export function opensMenu(file: string, window: PackWindowName, menu: string): boolean {
  return windowNodes(sourceFile(file), window).some((n) =>
    (n.triggers ?? []).some((t) => t.run?.kind === "menu" && t.run.arg === menu)
  );
}

/** The views the pack's buddy list lays (`view:<key>` nodes), in tree order. */
function buddyViews(file: string): string[] {
  const keys = windowNodes(sourceFile(file), "main")
    .filter((n) => n.role?.kind === "view" && n.role.key)
    .map((n) => n.role?.key ?? "");
  return [...new Set(keys)];
}

/**
 * The views the Host opens as a panel rather than switching to
 * (`crates/rekindle-node/src/host/skin/actions.rs`: `ShowView(Notifications)`
 * opens the notifications panel), so no view-switch check expects them drawn.
 */
const PANEL_VIEWS = new Set(["notifications"]);

/** The views whose own button row (`buttonRow:<view>`) holds at least one button (panel views aside). */
export function buttonRowViews(file: string): string[] {
  return windowNodes(sourceFile(file), "main")
    .filter((n) => n.role?.kind === "buttonRow" && n.role.key)
    .filter((row) => nodesOf(row.children).some((c) => c.role?.kind === "button"))
    .map((row) => row.role?.key ?? "")
    .filter((v) => !PANEL_VIEWS.has(v));
}

const BUILTIN_RS = path.join(BUILTIN_DIR, "..", "src", "builtin.rs");

/** The skin a new identity opens on (`rekindle_skin::builtin::DEFAULT`, `builtin:<file>`). */
export function defaultPack(): SkinPack {
  const m = /pub const DEFAULT: &str = "builtin:([\w-]+)";/.exec(readFileSync(BUILTIN_RS, "utf8"));
  if (!m) throw new Error("rekindle_skin::builtin::DEFAULT not found");
  const pack = shippedPacks().find((p) => p.file === m[1]);
  if (!pack) throw new Error(`the default skin ${m[1]} is not a shipped pack`);
  return pack;
}

/** The shipped pack whose buddy list's authored minimum is widest (Total Chaos today). */
export function widestBuddyList(): SkinPack {
  const width = (p: SkinPack): number => manifestOf(p.file).windows?.main?.minWidth ?? 0;
  const [widest] = [...shippedPacks()].sort((a, b) => width(b) - width(a));
  if (!widest) throw new Error("no shipped pack lays a buddy list");
  return widest;
}

/** The buddy-list views the pack switches with its own tab or knob, in tree order (panel views aside). */
export function switchedViews(file: string): string[] {
  return buddyViews(file).filter(
    (v) =>
      !PANEL_VIEWS.has(v) &&
      (hasRole(file, "main", `tab:${v}`) || hasRole(file, "main", `knob:${v}`))
  );
}

/**
 * The buddy-list views a pack's view-less popup pages, in tree order: the
 * tabs (`tab:<view>`) of a `windows.main` popup that lays no view of its own
 * (StealthX's MainMenuPopup rail), each a view the buddy list lays.
 */
export function popupRailViews(file: string): string[] {
  const popups = manifestOf(sourceFile(file)).windows?.main?.popups;
  const laid = buddyViews(file);
  const out = new Set<string>();
  for (const popup of Object.values(popups ?? {})) {
    const nodes = nodesOf(popup.tree);
    if (nodes.some((n) => n.role?.kind === "view" || n.role?.kind === "views")) continue;
    for (const n of nodes)
      if (n.role?.kind === "tab" && n.role.key && laid.includes(n.role.key)) out.add(n.role.key);
  }
  return [...out];
}
