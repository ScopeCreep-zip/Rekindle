// Branding across the app's window kinds and every built-in skin.
import { browser, expect } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  sleep,
  switchTo,
  WAIT_MS,
  waitUntil,
} from "../../../walk/helpers.ts";
import {
  BUDDY,
  LOGIN,
  menu,
  openAddFriend,
  openSettings,
  SETTINGS,
  underTree,
} from "../../../walk/nav.ts";
import {
  controlsOutOfReach,
  marksUnbranded,
  popupMarkFindings,
  unopenedLaunches,
  windowBrandFindings,
} from "../../brand_marks.ts";
import { contextMenuFindings, menuEvidence } from "../../brand_menus.ts";
import { skinLoadDialogLabels, trayLabels } from "../../brand_native.ts";
import { markNodes, type PackBrand, packBrand, packPopupNames } from "../../brand_pack.ts";
import { appWindowKinds, openAuxiliaryWindows, withCallWindow } from "../../brand_windows.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import {
  applySkin,
  createIdentity,
  friendsView,
  logOut,
  newUser,
  setLoginSkin,
  skinShown,
  type User,
  unlock,
} from "../../journeys.ts";
import { floorBelowMin } from "../../pack-roles.ts";
import { compactFindings } from "../../reflow_faults.ts";
import { shot } from "../../shots.ts";
import { openSkinWindows, type SkinWindow } from "../../skin_windows.ts";
import { windowKind } from "../../skin-art.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { befriendFleet } from "../../social.ts";
import { squeezedSize } from "../../squeeze.ts";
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
async function menusShowXfire(brand?: PackBrand, evidence?: string): Promise<string[]> {
  const out: string[] = [];
  const actions = (await browser.execute(() =>
    Array.from(
      document.querySelectorAll<HTMLElement>(
        ":is(.skin-tree, .skin-reflow) [data-skin-action^='menu:']"
      )
    )
      .filter((el) => el.checkVisibility())
      .map((el) => el.getAttribute("data-skin-action") ?? "")
  )) as string[];
  for (const action of [...new Set(actions)]) {
    await press(
      browser,
      await shown(browser, `:is(.skin-tree, .skin-reflow) [data-skin-action="${action}"]`)
    );
    await shown(browser, ".menu-dropdown");
    for (const found of await xfireShown()) out.push(`${action}: ${found}`);
    if (brand && evidence) {
      const faults = await menuEvidence(
        ".menu-dropdown",
        brand,
        `${evidence}-${action.replace(":", "-")}`
      );
      out.push(...faults.map((f) => `${action}: ${f}`));
    }
    await browser.keys("Escape");
    await sleep(300);
  }
  if (brand && evidence) out.push(...(await contextMenuFindings(brand, evidence)));
  return out;
}

const GROUP = `Brand Squad ${Date.now() % 100000}`;
const COMMUNITY = `Brand Hall ${Date.now() % 100000}`;

/** The group header's controls fit and receive their own pointer presses. */
async function groupHeaderFindings(): Promise<string[]> {
  return browser.execute(() => {
    const header = document.querySelector<HTMLElement>(".group-chat-header");
    if (!header) return ["missing group chat header"];
    const leave = header.querySelector(".group-chat-leave");
    if (!leave) return ["missing group Leave button"];

    const box = header.getBoundingClientRect();
    const faults: string[] = [];
    if (header.scrollWidth > header.clientWidth || header.scrollHeight > header.clientHeight) {
      faults.push("group chat header has scroll overflow");
    }
    const controls: { name: string; rect: DOMRect }[] = [];
    for (const el of header.querySelectorAll("button, input, .group-chat-member")) {
      if (!el.checkVisibility()) continue;
      const rect = el.getBoundingClientRect();
      const name = el.getAttribute("aria-label") || el.textContent?.trim() || el.tagName;
      if (
        rect.left < box.left - 1 ||
        rect.right > box.right + 1 ||
        rect.top < box.top - 1 ||
        rect.bottom > box.bottom + 1
      ) {
        faults.push(`${name} extends outside the group header`);
      }
      const overlap = controls.find(
        ({ rect: other }) =>
          rect.left < other.right &&
          rect.right > other.left &&
          rect.top < other.bottom &&
          rect.bottom > other.top
      );
      if (overlap) faults.push(`${name} overlaps ${overlap.name}`);
      controls.push({ name, rect });
      if (!el.matches("button, input")) continue;
      const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
      if (!el.contains(hit)) faults.push(`${name}'s centre misses its control`);
    }
    return faults;
  });
}

/**
 * Where the window `browser` is in fails to draw the Rekindle mark on the
 * nodes `marks`, in each layout it can lay (ADR 0024): authored, then
 * reflowed below its served minimum width, then authored again. On native
 * Wayland the window keeps its size (xdg-shell): it is checked once, in the
 * layout that size gives.
 */
async function markFindings(w: SkinWindow, file: string, brand: PackBrand): Promise<string[]> {
  const found: string[] = [];
  const check = async (mode: string): Promise<void> => {
    await sleep(500);
    await shot(`${file}-${w.label}-marks-${mode}`);
    for (const f of await marksUnbranded(brand.nodes)) found.push(`${w.label} ${mode}: ${f}`);
    for (const f of await windowBrandFindings(brand)) found.push(`${w.label} ${mode}: ${f}`);
    const menus = await menusShowXfire(brand, `${file}-${w.label}-${mode}`);
    found.push(...menus.map((f) => `${w.label} ${mode}: ${f}`));
    for (const f of await controlsOutOfReach()) found.push(`${w.label} ${mode}: ${f}`);
    if (w.label === "chat") {
      const unnamed = await browser.execute(
        () =>
          Array.from(document.querySelectorAll(".chat-peer-status button")).filter(
            (button) => button.checkVisibility() && !button.getAttribute("aria-label")?.trim()
          ).length
      );
      if (unnamed > 0)
        found.push(`${w.label} ${mode}: ${unnamed} chat toolbar buttons have no label`);
    }
    if (w.label === "group-chat") {
      for (const f of await groupHeaderFindings()) found.push(`${w.label} ${mode}: ${f}`);
    }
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
  // ADR 0024: a window lays reflowed only below its validated minimum, and
  // the desktop holds it at its floor. Where the floor is that minimum (the
  // pack's reflow is not usable smaller, `pack_floor`), the window always
  // lays authored: there is no reflowed layout to check.
  if (!floorBelowMin(limits)) {
    console.log(
      `[branding] ${file} ${w.label}: floor ${limits.floor.width}x${limits.floor.height} is its minimum ${limits.min.width}x${limits.min.height}; it never lays reflowed, so only authored is checked`
    );
    return found;
  }
  await sizeWindow(browser, squeezedSize(limits));
  await skinLayoutShown(browser, "reflowed", `${file} ${w.label} squeezed`);
  await check("reflowed");
  await layAuthored(browser, `${file} ${w.label} marks, restored`);
  return found;
}

/**
 * Every pack's community frame, by the standard model's slots. On X11 it
 * lays authored (laid so again after its reflowed check). On native
 * Wayland the switch's logged read-back says whether the window took the
 * pack's default or kept its size (GTK 3 on a compositor marking it tiled,
 * ADR 0024), and the window lays as its actual size asks: the frame
 * checked where that is authored, the compact layout's checks where it is
 * reflowed. Authored, the conversation and its composer are inside the
 * window, side by side in width, the composer under the conversation.
 */
async function checkCommunityFrame(file: string, label: string, mark: number): Promise<void> {
  if (nativeWayland(browser)) {
    const outcome = await switchOutcome(label, mark);
    const view = (await browser.execute(() => ({
      width: innerWidth,
      height: innerHeight,
    }))) as { width: number; height: number };
    const served = await servedMode(browser, view);
    if (!served) throw new Error(`${file}: the community lays no skin tree`);
    console.log(`[branding] ${file} community: switch ${outcome}; ${served.why}`);
    await skinLayoutShown(browser, served.want, `${file} community (${served.why})`);
    if (served.want === "reflowed") {
      await shot(`${file}-community`);
      expect(await compactFindings(browser)).toEqual([]);
      return;
    }
  }
  const fits = await browser.execute(() => {
    const tree = document.querySelector(".skin-tree");
    const box = (role: string) =>
      tree?.querySelector(`[data-skin-role="${role}"]`)?.getBoundingClientRect();
    const area = box("slot:chatArea");
    const edit = box("slot:chatEdit");
    if (!area || !edit) return { slots: false };
    const inside = (r: DOMRect) =>
      r.left >= 0 && r.top >= 0 && r.right <= innerWidth + 1 && r.bottom <= innerHeight + 1;
    return {
      slots: true,
      inWindow: inside(area) && inside(edit),
      beside: edit.left < area.right && area.left < edit.right,
      under: edit.top >= area.bottom - 1,
    };
  });
  await shot(`${file}-community`);
  expect(await skinLayoutOf(browser)).toBe("authored");
  expect(fits).toEqual({ slots: true, inWindow: true, beside: true, under: true });
}

async function signedInFindings(
  windows: SkinWindow[],
  href: string,
  file: string,
  brand: PackBrand,
  kinds: Set<string>,
  community: string,
  communityMark: number
): Promise<string[]> {
  const found: string[] = [];
  // Inspect every mounted kind, including app-owned frames. The shared
  // journey supplies handles for the conversations with layout checks.
  for (const handle of await browser.getWindowHandles()) {
    await browser.switchToWindow(handle);
    await skinShown(browser, href);
    const kind = await windowKind();
    const w = windows.find((entry) => entry.handle === handle);
    if (w && (await servesTree(browser))) {
      found.push(...(await markFindings(w, file, brand)));
      if (w.label === "community") await checkCommunityFrame(file, community, communityMark);
    } else {
      await shot(`${file}-${kind}-frame`);
      for (const f of await windowBrandFindings(brand)) found.push(`${kind}: ${f}`);
    }
    kinds.add(kind);
  }
  return found;
}

async function dialogFindings(file: string, brand: PackBrand): Promise<string[]> {
  await switchTo(browser, SETTINGS);
  await (await byText(browser, ".form-tab", "About")).click();
  await shown(browser, ".settings-about-text");
  await shot(`${file}-settings-about`);
  const findings = await windowBrandFindings(brand);
  await switchTo(browser, BUDDY);
  await friendsView(browser);
  const dialog = '[role="dialog"]';
  // Shared Modal and the app-wide shortcuts dialog both portal outside the frame.
  await openAddFriend(browser);
  await shown(browser, dialog);
  await shot(`${file}-add-friend-dialog`);
  findings.push(...(await windowBrandFindings(brand, { scope: dialog })));
  await browser.keys("Escape");
  await gone(browser, dialog);
  if (await underTree(browser)) {
    await menu(browser, "Rekindle", "New Chat…");
  } else {
    await press(browser, await shown(browser, '[aria-label="New Chat"]'));
  }
  await shown(browser, dialog);
  await shot(`${file}-new-chat-dialog`);
  findings.push(...(await windowBrandFindings(brand, { scope: dialog })));
  await browser.keys("Escape");
  await gone(browser, dialog);
  const mod = process.platform === "darwin" ? "Meta" : "Control";
  await browser.keys([mod, "/"]);
  await browser.keys([mod]);
  await shown(browser, ".shortcuts-help-chord");
  await shot(`${file}-shortcuts-dialog`);
  findings.push(...(await windowBrandFindings(brand, { scope: dialog })));
  await browser.keys("Escape");
  await gone(browser, dialog);
  return findings;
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
    await openAuxiliaryWindows(peers[1].publicKey);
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
      const ad = await browser.execute(() => {
        const slot = document.querySelector(".skin-tree .skin-ad");
        const banner = slot?.querySelector(".skin-ad-banner");
        const mark = banner?.querySelector("svg");
        if (!slot || !banner || !mark) return false;
        const box = slot.getBoundingClientRect();
        const fill = banner.getBoundingClientRect();
        const shown = mark.getBoundingClientRect();
        return (
          box.width > 0 &&
          box.height > 0 &&
          shown.width > 0 &&
          shown.height > 0 &&
          fill.x === box.x &&
          fill.y === box.y &&
          fill.width === box.width &&
          fill.height === box.height
        );
      });
      expect(ad).toBe(true);
      await shot("title-strip");
      const found = [
        ...(await xfireShown()),
        ...(await marksUnbranded(markNodes(pack.file))),
        ...(await menusShowXfire()),
      ];
      expect(found).toEqual([]);
    });
  }

  const checkedKinds = new Map<string, Set<string>>();

  it("the native tray menu and tooltip labels use Rekindle branding", () => {
    const labels = trayLabels();
    expect(labels).toContain("Show Rekindle");
    expect(labels).toContain("Quit Rekindle");
    expect(labels.filter((label) => /xfire/i.test(label))).toEqual([]);
  });

  it("native skin-load error dialogs use Rekindle branding", () => {
    expect(skinLoadDialogLabels().filter((label) => /xfire/i.test(label))).toEqual([]);
  });

  for (const pack of builtinPacks()) {
    it(`${pack.file}: signed-in frames, dialogs and pack popups use Rekindle branding`, async () => {
      const brand = packBrand(pack.file);
      const kinds = new Set<string>();
      checkedKinds.set(pack.file, kinds);
      await switchTo(browser, BUDDY);
      await openSettings(browser, "Appearance");
      // The Host logs the window's own label (`community-<id>`), which is
      // its WebDriver handle (Linux skc45: "community" matched no line).
      const community = windows.find((x) => x.label === "community")?.handle;
      if (!community) throw new Error("no community window");
      const communityMark = switchMark(community);
      const href = await applySkin(browser, me, pack.name);
      const found: string[] = [];
      found.push(
        ...(await signedInFindings(
          windows,
          href,
          pack.file,
          brand,
          kinds,
          community,
          communityMark
        ))
      );
      await withCallWindow(peers[0].publicKey, async () => {
        await skinShown(browser, href);
        await shot(`${pack.file}-call-frame`);
        for (const f of await windowBrandFindings(brand)) found.push(`call: ${f}`);
        kinds.add(await windowKind());
      });
      found.push(...(await dialogFindings(pack.file, brand)));
      // Each popup the four windows open (every pack that serves one), shot
      // while open and checked the same way.
      const checked = new Set<string>();
      const opened = new Set<string>();
      for (const w of windows) {
        await browser.switchToWindow(w.handle);
        await skinShown(browser, href);
        if (!(await servesTree(browser))) continue;
        found.push(
          ...(await popupMarkFindings(
            w,
            pack.file,
            brand.nodes,
            checked,
            opened,
            async (owner, name) => {
              await skinShown(browser, href);
              kinds.add(await windowKind());
              return [
                ...(await windowBrandFindings(brand, { popupOwner: owner })),
                ...(await menusShowXfire(brand, `${pack.file}-${w.label}-popup-${name}`)),
              ];
            }
          ))
        );
      }
      for (const name of packPopupNames(pack.file)) {
        if (!checked.has(name)) found.push(`No launcher opened the manifest popup ${name}`);
      }
      found.push(...(await unopenedLaunches(windows, opened)));
      expect(found).toEqual([]);
    });
  }
  // Login releases the signed-in windows. Run these cases after frame coverage.
  for (const pack of builtinPacks()) {
    it(`${pack.file}: login, account picker and identity creation use Rekindle branding`, async () => {
      await openSettings(browser, "Appearance");
      const href = await applySkin(browser, me, pack.name);
      await setLoginSkin(browser, me, pack.name);
      await logOut(browser, me);
      await skinShown(browser, href);
      const brand = packBrand(pack.file);
      const found = await windowBrandFindings(brand);
      const loginKind = await windowKind();
      await shot(`${pack.file}-login-unlock`);
      await press(browser, await byText(browser, "button.form-btn-secondary", "Switch Account"));
      await shown(browser, ".account-picker");
      await shot(`${pack.file}-login-picker`);
      found.push(...(await windowBrandFindings(brand)));
      await press(browser, await shown(browser, ".account-bubble-delete"));
      await shown(browser, ".intent-dialog", NET_WAIT_MS);
      await shot(`${pack.file}-login-delete-review`);
      found.push(...(await windowBrandFindings(brand, { scope: ".intent-dialog" })));
      await resolveIntent(browser, { passphrase: me.passphrase, cancel: true });
      await press(browser, await shown(browser, ".account-create-btn"));
      await shown(browser, 'input[placeholder="Display Name (optional)"]');
      await shot(`${pack.file}-login-create`);
      found.push(...(await windowBrandFindings(brand)));
      await press(browser, await byText(browser, "button.form-btn-secondary", "Back"));
      await press(browser, await byText(browser, ".account-bubble-select", me.displayName));
      await switchTo(browser, LOGIN);
      await unlock(browser, me);

      const kinds = checkedKinds.get(pack.file);
      if (!kinds) throw new Error(`${pack.file}: signed-in frames were never checked`);
      kinds.add(loginKind);
      // Packs without declared popups do not open a popup webview.
      const expected = appWindowKinds().filter(
        (kind) => kind !== "popup" || packPopupNames(pack.file).length > 0
      );
      expect([...kinds].sort()).toEqual(expected.sort());
      expect(found).toEqual([]);
    });
  }
});
