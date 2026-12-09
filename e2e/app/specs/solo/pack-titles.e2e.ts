// Lead (s54combat): a pack's menu and view titles draw the Host's words.
// Combat's menu titles (Rekindle, Tools, Help; the chat window's System,
// Actions, Help) were blank in its authored layout, and its `ConsoleText`
// captions (friends, servers, files) drew nothing in either layout. The Host
// now serves their labels, and every menu trigger's accessible name
// (`ShellNode.menuNames`); the shell draws the label in its authored box and
// names the trigger from the Host, with no name of its own (no ART_NAME).
// xSLIMFIRE lays each menu title's words twice when authored (`*MenuText`
// and its `*MenuTextT` second ink); reflowed, the words are drawn once and
// every press part stays. Each menubar the pack lays is drawn with its
// titles inked inside its band, and a chat title node draws the
// conversation's name (Linux T18, T20, T21; title_ink.ts).

import { browser, expect } from "@wdio/globals";
import { switchTo } from "../../../walk/helpers.ts";
import { BUDDY, closeSettings, openSettings, SETTINGS } from "../../../walk/nav.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import { createIdentity, newUser, openChat, type User } from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { hasRole, type PackWindowName, roleNodes, roleNodesWithin } from "../../pack-roles.ts";
import { shot } from "../../shots.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { befriendFleet } from "../../social.ts";
import { chatTitleFaults, menuBandFaults } from "../../title_ink.ts";
import {
  layAuthored,
  nativeWayland,
  servedMode,
  sizeWindow,
  skinLayoutShown,
  treeLimits,
} from "../../windows.ts";

/** What the window draws of its titles: each drawn title's words, and each menu trigger's name. */
interface Titles {
  menuTitles: string[];
  viewTitles: string[];
  /** Drawn titles whose words are blank or not painted. */
  blank: string[];
  /** Menu triggers with no accessible name. */
  unnamed: string[];
}

async function titles(): Promise<Titles> {
  return (await browser.execute(() => {
    const shown = (e: Element): boolean =>
      !e.closest("[hidden]") && e.getBoundingClientRect().width > 0;
    // Painted: a box of at least 4 px inside the window, visible, opaque ink.
    const painted = (e: HTMLElement): boolean => {
      const r = e.getBoundingClientRect();
      const cs = getComputedStyle(e);
      return (
        r.width >= 4 &&
        r.height >= 4 &&
        r.right > 0 &&
        r.left < innerWidth &&
        r.bottom > 0 &&
        r.top < innerHeight &&
        cs.visibility === "visible" &&
        cs.opacity !== "0" &&
        cs.color !== "rgba(0, 0, 0, 0)"
      );
    };
    const words = (sel: string, blank: string[]): string[] =>
      Array.from(document.querySelectorAll<HTMLElement>(sel))
        .filter(shown)
        .flatMap((n) => {
          const text = n.querySelector<HTMLElement>(
            ":scope > .skin-node-label .skin-node-label-text"
          );
          const said = (text?.textContent ?? "").trim();
          if (!text || said === "" || !painted(text)) {
            // A bitmap title draws its pack art instead (its name is the trigger's).
            if (!text && getComputedStyle(n).backgroundImage.includes("skin://")) return [];
            blank.push(`${n.dataset.skinNode} (${n.dataset.skinRole})`);
            return [];
          }
          return [said];
        });
    const blank: string[] = [];
    const menuTitles = words('.skin-tree [data-skin-role="menuTitle"]', blank);
    const viewTitles = words('.skin-tree [data-skin-role^="viewTitle:"]', blank);
    const unnamed = Array.from(document.querySelectorAll<HTMLElement>(".skin-tree .skin-menu"))
      .filter(shown)
      .filter((t) => !(t.getAttribute("aria-label") ?? "").trim())
      .map((t) => t.dataset.skinNode ?? "?");
    return { menuTitles, viewTitles, blank, unnamed };
  })) as Titles;
}

/** Apply `file`'s pack from Settings and come back to the buddy list showing it. */
async function apply(me: User, file: string): Promise<string> {
  const pack = builtinPacks().find((p) => p.file === file);
  if (!pack) throw new Error(`no built-in pack ${file}`);
  await switchTo(browser, BUDDY);
  await openSettings(browser, "Appearance");
  const href = await applySkin(browser, me, pack.name);
  await switchTo(browser, SETTINGS);
  await closeSettings(browser);
  await switchTo(browser, BUDDY);
  await skinShown(browser, href);
  return href;
}

describe("a pack's menu and view titles draw the Host's words (s54combat)", function () {
  this.timeout(1_200_000);
  const me: User = { ...newUser("packtitles"), displayName: "Ari" };
  let peers: Peer[] = [];

  before(async () => {
    await createIdentity(browser, me);
    peers = await startFleet(["Cara"]);
    await befriendFleet(browser, me, peers);
  });

  after(async () => {
    await stopFleet(peers);
  });

  // Linux s54combat: Combat's titles drew no words. In every pack, the
  // buddy list's and chat window's drawn titles show their words and each
  // menu trigger has the Host's name (a window laid reflowed is checked so
  // by layAuthored, never passed silently).
  for (const pack of builtinPacks()) {
    it(`${pack.file}: the buddy list's and chat window's titles show their words, each menu named by the Host`, async () => {
      const href = await apply(me, pack.file);
      const found: string[] = [];
      const check = async (where: string, window: PackWindowName): Promise<void> => {
        if (!(await layAuthored(browser, `${pack.file} ${where} titles`))) return;
        const got = await titles();
        console.log(`[titles] ${pack.file} ${where}: ${JSON.stringify(got)}`);
        await shot(`${pack.file}-${where}-titles`);
        for (const b of got.blank) found.push(`${where}: blank title ${b}`);
        for (const u of got.unnamed) found.push(`${where}: unnamed menu ${u}`);
        // Linux T20/T21: a pack's menubar drawn, its titles' words inked
        // inside its band (by pixels, not by the DOM).
        const bars = roleNodes(pack.file, window, "menuBar");
        const inBars = roleNodesWithin(pack.file, window, "menuTitle", "menuBar");
        const band = await menuBandFaults(browser, bars, inBars);
        console.log(
          `[titles] ${pack.file} ${where} menu bands ${JSON.stringify(bars)}: ${JSON.stringify(band)}`
        );
        for (const f of band) found.push(`${where}: ${f}`);
        // Linux T18: a pack's chat title node draws the conversation's name.
        if (window === "chat" && hasRole(pack.file, "chat", "chatTitle")) {
          const title = await chatTitleFaults(browser, "Cara");
          console.log(`[titles] ${pack.file} chat title: ${JSON.stringify(title)}`);
          for (const f of title) found.push(`${where}: ${f}`);
        }
      };
      await check("buddy", "main");
      await openChat(browser, "Cara");
      await skinShown(browser, href);
      await check("chat", "chat");
      await browser.closeWindow();
      expect(found).toEqual([]);
    });
  }

  // Linux skc37: reflowed, menu titles were drawn twice (a title and its
  // text layer). In every pack's reflowed buddy list no words are drawn
  // twice for different actions (two controls for one action keep theirs,
  // as the Host's rule says), and a pack's menus keep their triggers. The
  // window is squeezed to its own minimum (the floor the Host serves; T38:
  // it holds that against any smaller size); on native Wayland it keeps its
  // size. Either way the size must ask for the layout it lays (ADR 0024):
  // a pack whose served minimum is at or under the window's floor (XGlow's
  // buddy list) lays authored there, asserted so, never a silent pass.
  for (const pack of builtinPacks()) {
    it(`${pack.file}: reflowed, each menu title's words are drawn once, every menu kept`, async () => {
      await apply(me, pack.file);
      const size = await browser.getWindowSize();
      if (!nativeWayland(browser)) {
        const limits = await treeLimits(browser);
        if (!limits) throw new Error(`${pack.file}: the buddy list lays no skin tree`);
        await sizeWindow(browser, limits.floor);
      }
      const view = (await browser.execute(() => ({
        width: innerWidth,
        height: innerHeight,
      }))) as {
        width: number;
        height: number;
      };
      const served = await servedMode(browser, view);
      if (!served) throw new Error(`${pack.file}: the buddy list lays no skin tree`);
      await skinLayoutShown(
        browser,
        served.want,
        `${pack.file} at ${view.width}x${view.height} (${served.why})`
      );
      if (served.want === "authored") {
        console.log(
          `[titles] ${pack.file}: ${view.width}x${view.height} lays authored (${served.why}); no reflowed titles to check`
        );
        if (!nativeWayland(browser)) await sizeWindow(browser, size);
        return;
      }
      const got = (await browser.execute(() => {
        const shown = (e: Element): boolean =>
          !e.closest("[hidden]") && e.getBoundingClientRect().width > 0;
        const words = new Map<string, Set<string>>();
        for (const t of Array.from(
          document.querySelectorAll<HTMLElement>(".skin-reflow .skin-node-label-text")
        ).filter(shown)) {
          const w = (t.textContent ?? "").trim().toLowerCase();
          if (!w) continue;
          const owner = t.closest<HTMLElement>("[data-skin-node]");
          const run =
            owner?.closest<HTMLElement>("[data-skin-action]")?.dataset.skinAction ??
            owner?.dataset.skinNode ??
            "";
          words.set(w, (words.get(w) ?? new Set()).add(run));
        }
        const twice = [...words].filter(([, runs]) => runs.size > 1).map(([w]) => w);
        const menus = Array.from(
          document.querySelectorAll<HTMLElement>('.skin-reflow [data-skin-role="menuTitle"]')
        ).filter(shown).length;
        const triggers = Array.from(
          document.querySelectorAll<HTMLElement>(".skin-reflow .skin-menu")
        ).filter(shown).length;
        return { twice, menus, triggers };
      })) as { twice: string[]; menus: number; triggers: number };
      console.log(`[titles] ${pack.file} reflowed: ${JSON.stringify(got)}`);
      await shot(`${pack.file}-reflowed-titles`);
      if (!nativeWayland(browser)) await sizeWindow(browser, size);
      expect(got.twice).toEqual([]);
      if (got.menus > 0) expect(got.triggers).toBeGreaterThan(0);
    });
  }
});
