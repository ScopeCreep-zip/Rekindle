// No Xfire branding anywhere the user sees (owner ruling 2026-11-23; plan BR,
// CLAUDE.md "1:1 Xfire look, Rekindle brand"): in every built-in skin, the
// buddy list and every menu its tree opens, and Settings' Appearance and
// About tabs show no "Xfire" in their text, accessible names, tooltips or
// placeholders, link to no xfire.com, and title no window "Xfire". The look
// stays the pack's; only the name and the mark are Rekindle's: every node
// that shows Xfire's mark (`markNodes`, by name or by the art it paints) in
// the buddy list, the 1:1 chat, the group chat and the community window,
// authored and reflowed, draws the Rekindle mark over its box and none of
// the pack's art. Ari (the app) befriends the fleet's Cara and Dan so a chat
// and a group of three open.
import { browser, expect } from "@wdio/globals";
import {
  byText,
  press,
  shown,
  sleep,
  switchTo,
  WAIT_MS,
  waitUntil,
} from "../../../walk/helpers.ts";
import { BUDDY, openSettings, SETTINGS } from "../../../walk/nav.ts";
import { markNodes, marksUnbranded, packPopupNames, popupMarkFindings } from "../../brand_marks.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import { applySkin, createIdentity, newUser, skinShown, type User } from "../../journeys.ts";
import { compactFindings } from "../../reflow_faults.ts";
import { shot } from "../../shots.ts";
import { openSkinWindows, type SkinWindow } from "../../skin_windows.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { befriendFleet } from "../../social.ts";
import { switchMark, switchOutcome } from "../../switch_log.ts";
import {
  layAuthored,
  nativeWayland,
  servedMode,
  servesTree,
  sizeWindow,
  skinLayoutOf,
  skinLayoutShown,
  treeLimits,
} from "../../windows.ts";

/**
 * Where the window `browser` is in shows Xfire: each finding names the place
 * (visible text, an attribute a user meets, a link target or the window's
 * title) and the words, up to 12.
 */
async function xfireShown(): Promise<string[]> {
  return (await browser.execute(() => {
    const XFIRE = /xfire/i;
    const out: string[] = [];
    const seen = (el: Element): boolean =>
      el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true });
    if (XFIRE.test(document.title)) out.push(`window title "${document.title}"`);
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const text = (n.textContent ?? "").trim();
      if (text && XFIRE.test(text) && n.parentElement && seen(n.parentElement))
        out.push(`text "${text.slice(0, 60)}"`);
    }
    // What a user meets besides the text: a screen reader's name, a tooltip,
    // a placeholder, an image's text and where a link goes.
    for (const el of Array.from(
      document.body.querySelectorAll("[alt], [title], [aria-label], [placeholder], a[href]")
    )) {
      for (const attr of ["alt", "title", "aria-label", "placeholder", "href"]) {
        const v = el.getAttribute(attr);
        if (v && XFIRE.test(v))
          out.push(`${attr} "${v.slice(0, 60)}" on ${el.tagName.toLowerCase()}`);
      }
    }
    return out.slice(0, 12);
  })) as string[];
}

/** Each menu the buddy list's tree opens (a pack's menu titles), by its served action, with its items' Xfire words. */
async function menusShowXfire(): Promise<string[]> {
  const out: string[] = [];
  const actions = (await browser.execute(() =>
    Array.from(document.querySelectorAll<HTMLElement>(".skin-tree [data-skin-action^='menu:']"))
      .filter((el) => el.checkVisibility())
      .map((el) => el.getAttribute("data-skin-action") ?? "")
  )) as string[];
  for (const action of [...new Set(actions)]) {
    await press(browser, await shown(browser, `.skin-tree [data-skin-action="${action}"]`));
    await shown(browser, ".menu-dropdown");
    for (const found of await xfireShown()) out.push(`${action}: ${found}`);
    await browser.keys("Escape");
    await sleep(300);
  }
  return out;
}

const GROUP = `Brand Squad ${Date.now() % 100000}`;
const COMMUNITY = `Brand Hall ${Date.now() % 100000}`;

/**
 * Where the window `browser` is in fails to draw the Rekindle mark on the
 * nodes `marks`, in each layout it can lay (ADR 0024): authored, then
 * reflowed below its served minimum width, then authored again. On native
 * Wayland the window keeps its size (xdg-shell): it is checked once, in the
 * layout that size gives.
 */
async function markFindings(w: SkinWindow, file: string, marks: string[]): Promise<string[]> {
  const found: string[] = [];
  const check = async (mode: string): Promise<void> => {
    await sleep(500);
    await shot(`${file}-${w.label}-marks-${mode}`);
    for (const f of await marksUnbranded(marks)) found.push(`${w.label} ${mode}: ${f}`);
  };
  if (nativeWayland(browser)) {
    await waitUntil(
      async () => (await skinLayoutOf(browser)) !== undefined,
      WAIT_MS,
      `${w.label}: no skin frame`
    );
    await check((await skinLayoutOf(browser)) ?? "unlaid");
    return found;
  }
  await layAuthored(browser, `${file} ${w.label} marks`);
  await check("authored");
  const limits = await treeLimits(browser);
  if (!limits) return found;
  await sizeWindow(browser, {
    width: Math.max(200, limits.min.width - 80),
    height: limits.min.height,
  });
  await skinLayoutShown(browser, "reflowed", `${file} ${w.label} squeezed`);
  await check("reflowed");
  await layAuthored(browser, `${file} ${w.label} marks, restored`);
  return found;
}

/**
 * Total Chaos's community frame. On X11 it lays authored (laid so again
 * after its reflowed check). On native Wayland the switch's logged
 * read-back says whether the window took the pack's default or kept its
 * size (GTK 3 on a compositor marking it tiled, ADR 0024), and the window
 * lays as its actual size asks: the frame checked where that is authored,
 * the compact layout's checks where it is reflowed.
 */
async function checkTotalChaosCommunityFrame(label: string, mark: number): Promise<void> {
  if (nativeWayland(browser)) {
    const outcome = await switchOutcome(label, mark);
    const view = (await browser.execute(() => ({
      width: innerWidth,
      height: innerHeight,
    }))) as { width: number; height: number };
    const served = await servedMode(browser, view);
    if (!served) throw new Error("Total Chaos's community lays no skin tree");
    console.log(`[branding] Total Chaos community: switch ${outcome}; ${served.why}`);
    await skinLayoutShown(browser, served.want, `Total Chaos community (${served.why})`);
    if (served.want === "reflowed") {
      await shot("total-chaos-community");
      expect(await compactFindings(browser)).toEqual([]);
      return;
    }
  }
  const fits = await browser.execute(() => {
    const tree = document.querySelector(".skin-tree");
    const box = (selector: string) => tree?.querySelector(selector)?.getBoundingClientRect();
    const title = box('[data-skin-node="MainTitleBar"]');
    const menu = box('[data-skin-node="MenuBar"]');
    const body = box('[data-skin-node="Content"]');
    const area = box('[data-skin-role="slot:chatArea"]');
    const edit = box('[data-skin-role="slot:chatEdit"]');
    if (!title || !menu || !body || !area || !edit) return null;
    return {
      titleGap: Math.round(menu.top - title.bottom),
      menuGap: Math.round(body.top - menu.bottom),
      conversationInset: area.left > body.left && area.right < body.right,
      composerAligned:
        edit.left === area.left && edit.right === area.right && edit.top === area.bottom,
    };
  });
  await shot("total-chaos-community");
  expect(await skinLayoutOf(browser)).toBe("authored");
  expect(fits).toEqual({
    titleGap: 0,
    menuGap: 0,
    conversationInset: true,
    composerAligned: true,
  });
}

/**
 * The launchers that broke before, by `<window label>:<popup name>`, that
 * never opened their popup: StealthX's MENU in the community window (no
 * popup runner and no grant there), and Combat's info switches, whose first
 * press trigger is a group page.
 */
function neverOpened(file: string, opened: Set<string>): string[] {
  const want: Record<string, string[]> = {
    stealthx: ["community:ChatMenuPopup"],
    combat: ["buddy-list:CombatInfoSkin", "chat:CombatInfoSkin"],
  };
  return (want[file] ?? [])
    .filter((at) => !opened.has(at))
    .map((at) => `${at} was never opened (opened: ${[...opened].join(", ")})`);
}

describe("no Xfire branding where the user sees", function () {
  this.timeout(2_400_000);
  const me: User = { ...newUser("branding"), displayName: "Ari" };
  let peers: Peer[] = [];
  let windows: SkinWindow[] = [];

  before(async () => {
    await createIdentity(browser, me);
    peers = await startFleet(["Cara", "Dan"]);
    await befriendFleet(browser, me, peers);
    windows = await openSkinWindows(browser, me, { group: GROUP, community: COMMUNITY });
    await switchTo(browser, BUDDY);
    await openSettings(browser, "Appearance");
  });

  after(async () => {
    await stopFleet(peers);
  });

  it("Settings' About and Appearance tabs say Rekindle, never Xfire", async () => {
    await switchTo(browser, SETTINGS);
    await (await byText(browser, ".form-tab", "About")).click();
    await shown(browser, ".settings-about-text");
    await shot("about");
    expect(await xfireShown()).toEqual([]);
    await (await byText(browser, ".form-tab", "Appearance")).click();
    await shown(browser, ".skin-row .skin-name");
    await shot("appearance");
    expect(await xfireShown()).toEqual([]);
  });

  // The owner's credits ruling (2026-11-23): a pack's credits keep the
  // "Xfire, Inc." attribution as text, and no xfire.com address is served.
  it("Classic's credits attribute Xfire, Inc. as text, with no xfire.com", async () => {
    await switchTo(browser, SETTINGS);
    await (await byText(browser, ".form-tab", "Appearance")).click();
    const info = await shown(browser, '.skin-info[aria-label="Credits for Classic"]');
    await info.scrollIntoView({ block: "center" });
    await press(browser, info);
    const credits = await shown(browser, '.skin-credits[aria-label="Credits for Classic"]');
    await credits.scrollIntoView({ block: "center" });
    await shot("classic-credits");
    const text = await credits.getText();
    expect(text).toContain("Xfire, Inc.");
    expect(text.toLowerCase()).not.toContain("xfire.com");
    await press(browser, info);
  });

  for (const pack of builtinPacks()) {
    it(`${pack.file}: the buddy list and its menus show no Xfire`, async () => {
      const href = await applySkin(browser, me, pack.name);
      await switchTo(browser, BUDDY);
      await skinShown(browser, href);
      // Each logo's mark in the box the pack authored for it (ADR 0024).
      if (!(await layAuthored(browser, `${pack.file} logos`))) return;
      await shot("title-strip");
      const found = [
        ...(await xfireShown()),
        ...(await marksUnbranded(markNodes(pack.file))),
        ...(await menusShowXfire()),
      ];
      expect(found).toEqual([]);
    });
  }

  for (const pack of builtinPacks()) {
    it(`${pack.file}: the chat, group chat and community windows and every pack popup draw the Rekindle mark on every Xfire mark`, async () => {
      const marks = markNodes(pack.file);
      await switchTo(browser, BUDDY);
      await openSettings(browser, "Appearance");
      // The Host logs the window's own label (`community-<id>`), which is
      // its WebDriver handle (Linux skc45: "community" matched no line).
      const community = windows.find((x) => x.label === "community")?.handle;
      if (!community) throw new Error("no community window");
      const communityMark = switchMark(community);
      const href = await applySkin(browser, me, pack.name);
      const found: string[] = [];
      for (const w of windows.filter((x) => x.label !== "buddy-list")) {
        await browser.switchToWindow(w.handle);
        await skinShown(browser, href);
        // A pack that skins no such window leaves it the app's own layout.
        if (!(await servesTree(browser))) continue;
        found.push(...(await markFindings(w, pack.file, marks)));
        if (pack.file === "total-chaos" && w.label === "community") {
          await checkTotalChaosCommunityFrame(community, communityMark);
        }
      }
      // Each popup the four windows open (every pack that serves one), shot
      // while open and checked the same way.
      const checked = new Set<string>();
      const opened = new Set<string>();
      for (const w of windows) {
        await browser.switchToWindow(w.handle);
        await skinShown(browser, href);
        if (!(await servesTree(browser))) continue;
        found.push(...(await popupMarkFindings(w, pack.file, marks, checked, opened)));
      }
      for (const name of packPopupNames(pack.file)) {
        if (!checked.has(name)) found.push(`No launcher opened the manifest popup ${name}`);
      }
      found.push(...neverOpened(pack.file, opened));
      expect(found).toEqual([]);
    });
  }
});
