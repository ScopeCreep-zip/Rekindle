// No Xfire branding anywhere the user sees (owner ruling 2026-11-23; plan BR,
// CLAUDE.md "1:1 Xfire look, Rekindle brand"): in every built-in skin, the
// buddy list and every menu its tree opens, and Settings' Appearance and
// About tabs show no "Xfire" in their text, accessible names, tooltips or
// placeholders, link to no xfire.com, and title no window "Xfire". The look
// stays the pack's; only the name and the mark are Rekindle's.
import { browser, expect } from "@wdio/globals";
import { byText, press, shown, sleep, switchTo } from "../../../walk/helpers.ts";
import { BUDDY, openSettings, SETTINGS } from "../../../walk/nav.ts";
import { applySkin, createIdentity, newUser, skinShown, type User } from "../../journeys.ts";
import { shot } from "../../shots.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { layAuthored } from "../../windows.ts";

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

/**
 * The buddy list's logo nodes and branded decor (plan BR) that do not draw
 * the Rekindle mark in their box: each must hold a visible brand glyph
 * (`.skin-node-glyph-brand`) inside its own box, over the pack's art.
 */
async function logosUnbranded(): Promise<string[]> {
  return (await browser.execute(() => {
    const DECOR = ["TheX", "TheXCover", "InfoLogo", "Logo2"];
    const nodes = Array.from(
      document.querySelectorAll<HTMLElement>(".skin-tree [data-skin-node]")
    ).filter((el) => el.dataset.skinRole === "logo" || DECOR.includes(el.dataset.skinNode ?? ""));
    const out: string[] = nodes.flatMap((el) => {
      if (!el.checkVisibility()) return [];
      const id = el.dataset.skinNode ?? "?";
      // Inside a branded node (Classic's TheX and TheXCover in its
      // XfireLogo, BR-E): the ancestor's mark covers it, so it draws neither
      // its own mark nor any art of its own.
      const branded = el.parentElement?.closest<HTMLElement>(
        "[data-skin-node]:has(> .skin-node-label .skin-node-glyph-brand)"
      );
      if (branded) {
        const own = el.querySelector(":scope > .skin-node-label .skin-node-glyph-brand");
        const art = getComputedStyle(el).backgroundImage;
        if (own) return [`${id} draws a second mark inside ${branded.dataset.skinNode ?? "?"}`];
        return art && art !== "none"
          ? [`${id} draws art inside ${branded.dataset.skinNode ?? "?"}`]
          : [];
      }
      const mark = el.querySelector<SVGElement>(":scope > .skin-node-label .skin-node-glyph-brand");
      if (!mark || !mark.checkVisibility()) return [`${id} draws no Rekindle mark`];
      const n = el.getBoundingClientRect();
      const m = mark.getBoundingClientRect();
      const inside =
        m.width > 0 &&
        m.height > 0 &&
        m.left >= n.left - 0.5 &&
        m.top >= n.top - 0.5 &&
        m.right <= n.right + 0.5 &&
        m.bottom <= n.bottom + 0.5;
      return inside ? [] : [`${id}'s mark lies outside its box`];
    });
    // The title strip's logo, where the skin shows one: the mark drawn inside
    // it (SkinApplied.titleLogo), and no pack art behind it.
    const strip = document.querySelector<HTMLElement>(".xfire-titlebar-logo");
    if (strip && strip.checkVisibility()) {
      const art = getComputedStyle(strip).backgroundImage;
      if (art && art !== "none") out.push(`the title strip's logo draws "${art.slice(0, 80)}"`);
      if (!strip.querySelector(".skin-node-glyph-brand"))
        out.push("the title strip's logo draws no Rekindle mark");
    }
    return out;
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

describe("no Xfire branding where the user sees", function () {
  this.timeout(900_000);
  const me: User = newUser("branding");

  before(async () => {
    await createIdentity(browser, me);
    await openSettings(browser, "Appearance");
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
        ...(await logosUnbranded()),
        ...(await menusShowXfire()),
      ];
      expect(found).toEqual([]);
    });
  }
});
