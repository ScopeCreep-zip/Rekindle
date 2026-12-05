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
