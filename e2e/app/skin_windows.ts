// The four windows a pack skins, opened once for a spec that checks each
// pack in each (plan SB1, BR): the buddy list, a 1:1 chat with Cara, a group
// chat of three with Cara and Dan, and a community. The app's user has
// befriended the fleet's Cara and Dan (`befriendFleet`) before.

import type { Browser } from "webdriverio";
import { switchTo } from "../walk/helpers.ts";
import { BUDDY } from "../walk/nav.ts";
import {
  createCommunity,
  createGroup,
  openChat,
  openCommunity,
  openGroup,
  type User,
} from "./journeys.ts";

/** A skinned window's handle and the kind its root names (`data-window`). */
export interface SkinWindow {
  label: string;
  kind: string;
  handle: string;
}

/** Open the four skinned windows, the group and community named `group` and `community`. */
export async function openSkinWindows(
  b: Browser,
  me: User,
  { group, community }: { group: string; community: string }
): Promise<SkinWindow[]> {
  const windows: SkinWindow[] = [];
  const add = async (label: string): Promise<void> => {
    windows.push({ label, kind: label, handle: await b.getWindowHandle() });
  };
  await add("buddy-list");
  await openChat(b, "Cara");
  await add("chat");
  await switchTo(b, BUDDY);
  // A group DM is 3–8 people (NewGroupModal MIN_PICKED = 2 friends besides us).
  await createGroup(b, me, group, ["Cara", "Dan"]);
  await openGroup(b, group);
  await add("group-chat");
  await switchTo(b, BUDDY);
  await createCommunity(b, me, community);
  await openCommunity(b, community);
  await add("community");
  return windows;
}
