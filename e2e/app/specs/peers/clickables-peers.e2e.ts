// Plan item 15c, the presses that need another person: the clickables walk
// (specs/solo/clickables.e2e.ts, e2e/app/clickables.ts) over windows where a
// friend and a fellow member are on screen. Alice and Bob, each their own
// app, Host and node (multiremote, wdio.peers.conf.ts), befriend each other;
// Alice creates a community and Bob joins it by invite. For every built-in
// pack, Alice walks her buddy list (Bob's friend row and its menu), her 1:1
// chat with Bob and her community window (Bob's member row: roles, timeout,
// voice moderation, kick and ban, each review cancelled); Bob walks his
// community window, where the owner's moderation items must be refused in
// the Host's words. Every press is logged and shot; each window prints its
// `[clickables-count]` line. Slices: CLICKABLES_PACKS, CLICKABLES_WINDOWS
// (the kinds `PEER_WINDOWS` walks) and CLICKABLES_LAYOUTS.

import { expect, multiRemoteBrowser } from "@wdio/globals";
import type { Browser } from "webdriverio";
import type { WindowKind } from "../../../../src/utils/window_kind.ts";
import { switchTo } from "../../../walk/helpers.ts";
import { BUDDY, openSettings } from "../../../walk/nav.ts";
import { slice, walkMatrix } from "../../clickables_matrix.ts";
import {
  acceptRequest,
  createCommunity,
  createIdentity,
  createInvite,
  friendCode,
  joinCommunity,
  newUser,
  openChat,
  openCommunity,
  pendingRequest,
  requestFriend,
  type User,
} from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { builtinPacks } from "../../skin-pack.ts";

const COMMUNITY = `Click Peers ${Date.now() % 100000}`;
const packs = builtinPacks().filter((p) => slice("CLICKABLES_PACKS")(p.file));
/**
 * Whether each window kind the app names (`WindowKind`) is walked here,
 * where a friend and a fellow member are on screen, or why not. Typed over
 * the app's `WindowKind`: a kind the app adds fails `pnpm typecheck` here
 * until it is placed (plan E7.14).
 */
const PEER_WINDOWS: Record<WindowKind, true | { skip: string }> = {
  login: { skip: "the walk runs signed in" },
  "buddy-list": true,
  settings: { skip: "nothing in it needs another person: the solo walk's" },
  "skin-editor": { skip: "nothing in it needs another person: skin-editor.e2e.ts's" },
  chat: true,
  "group-chat": { skip: "the solo walk opens a group with its fleet" },
  community: true,
  "community-browser": { skip: "no control opens it (xtask e2e_parity_windows EXEMPT)" },
  call: { skip: "a call needs a camera and microphone: the devices suites drive it" },
  profile: { skip: "the solo walk opens a friend's profile" },
  popup: { skip: "each popup is walked from the window whose launcher opens it" },
};
const KINDS = (Object.keys(PEER_WINDOWS) as WindowKind[]).filter(
  (k) => PEER_WINDOWS[k] === true && slice("CLICKABLES_WINDOWS")(k)
);

describe("presses that need a friend or a fellow member (item 15c, peers)", function () {
  this.timeout(24 * 3_600_000);
  const alice: User = { ...newUser("clicka"), displayName: "Alice" };
  const bob: User = { ...newUser("clickb"), displayName: "Bob" };
  const handles: Record<string, Record<string, string>> = { alice: {}, bob: {} };
  let shownPack = "";
  const sheets: Record<string, string> = {};

  const a = (): Browser => multiRemoteBrowser.getInstance("alice");
  const b = (): Browser => multiRemoteBrowser.getInstance("bob");

  before(async () => {
    await Promise.all([createIdentity(a(), alice), createIdentity(b(), bob)]);
    const hello = `clickables ${Date.now()}`;
    await requestFriend(a(), alice, await friendCode(b()), hello);
    await pendingRequest(b(), hello);
    await acceptRequest(b(), bob, hello);
    await createCommunity(a(), alice, COMMUNITY);
    const link = await createInvite(a(), alice, 1);
    await joinCommunity(b(), bob, link, COMMUNITY);
    for (const [who, br] of [
      ["alice", a()],
      ["bob", b()],
    ] as const) {
      handles[who]["buddy-list"] = BUDDY;
      if (who === "alice") {
        await openChat(br, bob.displayName);
        handles[who].chat = await br.getWindowHandle();
        await switchTo(br, BUDDY);
      }
      await openCommunity(br, COMMUNITY);
      handles[who].community = await br.getWindowHandle();
      await switchTo(br, BUDDY);
    }
  });

  /** Both apps show `pack` (once per pack). */
  async function showPack(file: string, name: string): Promise<void> {
    if (shownPack === file) return;
    for (const [who, br, user] of [
      ["alice", a(), alice],
      ["bob", b(), bob],
    ] as const) {
      await switchTo(br, BUDDY);
      await openSettings(br, "Appearance");
      sheets[who] = await applySkin(br, user, name);
    }
    shownPack = file;
  }

  for (const pack of packs) {
    for (const kind of KINDS) {
      it(`${pack.file}: ${kind}`, async () => {
        await showPack(pack.file, pack.name);
        const failed: string[] = [];
        for (const [who, br] of [
          ["alice", a()],
          ["bob", b()],
        ] as const) {
          const handle = handles[who][kind];
          if (!handle) continue;
          await br.switchToWindow(handle);
          await skinShown(br, sheets[who]);
          failed.push(...(await walkMatrix(br, pack.file, `${kind}@${who}`)));
        }
        expect(failed).toEqual([]);
      });
    }
  }
});
