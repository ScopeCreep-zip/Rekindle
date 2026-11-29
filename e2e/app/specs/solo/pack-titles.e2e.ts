// Lead (s54combat): a pack's menu and view titles draw the Host's words.
// Combat's menu titles (Rekindle, Tools, Help; the chat window's System,
// Actions, Help) were blank in its authored layout, and its `ConsoleText`
// captions (friends, servers, files) drew nothing in either layout. The Host
// now serves their labels, and every menu trigger's accessible name
// (`ShellNode.menuNames`); the shell draws the label in its authored box and
// names the trigger from the Host, with no name of its own (no ART_NAME).
// xSLIMFIRE lays each menu title's words twice when authored (`*MenuText`
// and its `*MenuTextT` second ink); reflowed, the words are drawn once and
// every press part stays.

import { browser, expect } from "@wdio/globals";
import { switchTo } from "../../../walk/helpers.ts";
import { BUDDY, closeSettings, openSettings, SETTINGS } from "../../../walk/nav.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import { createIdentity, newUser, openChat, type User } from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { shot } from "../../shots.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { befriendFleet } from "../../social.ts";
import { layAuthored, nativeWayland, sizeWindow, skinLayoutShown } from "../../windows.ts";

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

  it("combat: the buddy list's and chat window's titles show their words, each menu named by the Host", async () => {
    const href = await apply(me, "combat");
    if (!(await layAuthored(browser, "combat buddy list titles"))) return;
    const buddy = await titles();
    console.log(`[titles] combat buddy list: ${JSON.stringify(buddy)}`);
    await shot("combat-buddy-titles");
    await openChat(browser, "Cara");
    await skinShown(browser, href);
    if (!(await layAuthored(browser, "combat chat titles"))) return;
    const chat = await titles();
    console.log(`[titles] combat chat: ${JSON.stringify(chat)}`);
    await shot("combat-chat-titles");
    expect({ blank: buddy.blank, unnamed: buddy.unnamed }).toEqual({ blank: [], unnamed: [] });
    expect({ blank: chat.blank, unnamed: chat.unnamed }).toEqual({ blank: [], unnamed: [] });
    // The words Combat's titles were missing (Host labels: the pack's words, rebranded).
    expect(buddy.menuTitles.length).toBeGreaterThan(0);
    expect(buddy.viewTitles.length).toBeGreaterThan(0);
    expect(chat.menuTitles.length).toBeGreaterThan(0);
    await browser.closeWindow();
  });

  it("xslimfire: reflowed, each menu title's words are drawn once, every press part kept", async () => {
    await apply(me, "xslimfire");
    if (nativeWayland(browser)) {
      console.log(
        "[titles] xslimfire: native Wayland, the window keeps its size; reflowed pass skipped"
      );
      return;
    }
    const size = await browser.getWindowSize();
    await sizeWindow(browser, { width: 220, height: 320 });
    await skinLayoutShown(browser, "reflowed", "xslimfire squeezed");
    const got = (await browser.execute(() => {
      const shown = (e: Element): boolean =>
        !e.closest("[hidden]") && e.getBoundingClientRect().width > 0;
      const labels = Array.from(
        document.querySelectorAll<HTMLElement>(".skin-reflow .skin-node-label-text")
      )
        .filter(shown)
        .map((t) => (t.textContent ?? "").trim())
        .filter(Boolean);
      const twice = [...new Set(labels.filter((w, i) => labels.indexOf(w) !== i))];
      const triggers = Array.from(
        document.querySelectorAll<HTMLElement>(".skin-reflow .skin-menu")
      ).filter(shown).length;
      return { labels, twice, triggers };
    })) as { labels: string[]; twice: string[]; triggers: number };
    console.log(`[titles] xslimfire reflowed: ${JSON.stringify(got)}`);
    await shot("xslimfire-reflowed-titles");
    await sizeWindow(browser, size);
    expect(got.twice).toEqual([]);
    expect(got.triggers).toBeGreaterThan(0);
  });
});
