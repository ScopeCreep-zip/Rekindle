// Plan item 15c (triage "B · Follow-up", rows 14 and 15): every control a
// window offers does something a user can see. For every built-in pack, in
// the buddy list, a 1:1 chat, a group chat, a community window (its channel
// pane, member list and info), Profile and Settings, laid authored and then
// reflowed, and in every pack popup and info view their launchers open:
// every button, tab, link, menu title and skin action node is pressed from a
// clean window; every menu and cascade opened and each item pressed; each
// press must open a window, a menu, an intent review (cancelled here), a
// dialog, show a toast, or change a state or view, and a refused control
// must show the Host's words and do nothing. Each press is shot. Window and
// app controls (Minimize, Close, Exit, Log Off, a pack's website) are listed
// and named, never pressed (clickables.ts `guardOf`).
//
// The outcome oracle is the Host's action→outcome table once it is served
// (clickables.ts `oracle`); until then the outcome is read from the DOM.
//
// Ari (the app) befriends Cara and Dan (fleet), so a 1:1 chat with Cara, a
// group of three and Ari's own community can open (skin_windows.ts).
// Actions that need another member (moderating someone, a friend's
// community) are in specs/peers/clickables-peers.e2e.ts.
//
// Slices: CLICKABLES_PACKS (pack file stems), CLICKABLES_WINDOWS (window
// kinds, each walked or skipped with its reason in `REACH`) and
// CLICKABLES_LAYOUTS (authored, reflowed), each a comma list. Every press
// logs one `[clickables]` line; each window prints a `[clickables-count]`
// line (found, mapped, passed, refused, guarded, unreachable, failed) and its
// `[clickables-fail]` and `[clickables-refusal]` lines.

import { browser, expect } from "@wdio/globals";
import type { WindowKind } from "../../../../src/utils/window_kind.ts";
import { byText, press, shown, switchTo, waitForHandle } from "../../../walk/helpers.ts";
import { BUDDY, openSettings, SETTINGS } from "../../../walk/nav.ts";
import { slice, walkMatrix } from "../../clickables_matrix.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import { createIdentity, friendRow, newUser, type User } from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { openSkinWindows, type SkinWindow } from "../../skin_windows.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { befriendFleet } from "../../social.ts";

const GROUP = `Click Squad ${Date.now() % 100000}`;
const COMMUNITY = `Click Hall ${Date.now() % 100000}`;
const packs = builtinPacks().filter((p) => slice("CLICKABLES_PACKS")(p.file));
const windowWanted = slice("CLICKABLES_WINDOWS");
/** Why the walk does not press a window kind's controls itself. */
interface Skipped {
  skip: string;
}

/**
 * How this walk reaches each window kind the app names (`WindowKind`, the
 * kinds `<html data-window>` takes): one of the skinned windows it opens
 * (`openSkinWindows`), Profile or Settings, or the reason it does not. Typed
 * over the app's own `WindowKind`, so a kind the app adds fails `pnpm
 * typecheck` here until it is walked or skipped with a reason (plan E7.14).
 */
const REACH: Record<WindowKind, "opened" | "profile" | "settings" | Skipped> = {
  login: { skip: "the walk runs signed in; Log Off is a guarded control (clickables.ts guardOf)" },
  "buddy-list": "opened",
  settings: "settings",
  "skin-editor": { skip: "a Settings sub-window; its controls are skin-editor.e2e.ts's" },
  chat: "opened",
  "group-chat": "opened",
  community: "opened",
  "community-browser": {
    skip: "no control opens it (xtask e2e_parity_windows EXEMPT, kind:community-browser)",
  },
  call: { skip: "a call needs a camera and microphone: the devices suites drive it" },
  profile: "profile",
  popup: { skip: "each popup is walked from the window whose launcher opens it (walkPopups)" },
};
const KINDS = (Object.keys(REACH) as WindowKind[]).filter(
  (k) => typeof REACH[k] === "string" && windowWanted(k)
);

describe("every control does something a user can see (item 15c)", function () {
  this.timeout(24 * 3_600_000);
  const me: User = { ...newUser("clicks"), displayName: "Ari" };
  let peers: Peer[] = [];
  let windows: SkinWindow[] = [];
  /** The skin sheet each pack's windows show once applied. */
  const applied = new Map<string, string>();

  before(async () => {
    await createIdentity(browser, me);
    peers = await startFleet(["Cara", "Dan"]);
    await befriendFleet(browser, me, peers);
    windows = await openSkinWindows(browser, me, { group: GROUP, community: COMMUNITY });
  });

  after(async () => {
    await stopFleet(peers);
  });

  /** Show `pack` (once per pack) and wait until the window `b` is in shows it. */
  async function showPack(file: string, name: string): Promise<void> {
    if (!applied.has(file)) {
      await switchTo(browser, BUDDY);
      await openSettings(browser, "Appearance");
      applied.clear();
      applied.set(file, await applySkin(browser, me, name));
    }
  }

  /** The Profile window for Cara, from her row's menu. */
  async function openProfile(): Promise<void> {
    await switchTo(browser, BUDDY);
    const row = await friendRow(browser, peers[0].displayName.slice(0, 24));
    await browser.execute(
      (node: HTMLElement) => {
        const r = node.getBoundingClientRect();
        node.dispatchEvent(
          new MouseEvent("contextmenu", {
            bubbles: true,
            cancelable: true,
            button: 2,
            clientX: r.x + 5,
            clientY: r.y + 5,
          })
        );
      },
      row as unknown as HTMLElement
    );
    await shown(browser, ".context-menu");
    await press(browser, await byText(browser, ".context-menu-item", "View Profile"));
    await browser.switchToWindow(await waitForHandle(browser, (h) => h.startsWith("profile-")));
    await shown(browser, ".profile-actions");
  }

  for (const pack of packs) {
    for (const kind of KINDS) {
      it(`${pack.file}: ${kind}`, async () => {
        await showPack(pack.file, pack.name);
        const href = applied.get(pack.file) ?? "";
        if (REACH[kind] === "settings") {
          await openSettings(browser, "Profile");
          await switchTo(browser, SETTINGS);
        } else if (REACH[kind] === "profile") {
          await openProfile();
        } else {
          const w = windows.find((x) => x.label === kind);
          if (!w) throw new Error(`no ${kind} window was opened`);
          await browser.switchToWindow(w.handle);
          await skinShown(browser, href);
        }
        const opened = REACH[kind] === "opened";
        const failed = await walkMatrix(browser, pack.file, kind, opened);
        if (!opened) await browser.closeWindow().catch(() => undefined);
        // Every failure is listed above with its press, outcome and shot.
        expect(failed).toEqual([]);
      });
    }
  }
});
