// Plan E7.14 S5 and ST1. Check WCAG 1.4.3 contrast on the closed
// Application settings control and its open options under every built-in
// skin. SettingsSelect draws these options in a portaled listbox.

import { browser, expect } from "@wdio/globals";
import { byText, gone, Key, press, shown } from "../../../walk/helpers.ts";
import { openSettings } from "../../../walk/nav.ts";
import { applySkin, createIdentity, newUser, type User } from "../../journeys.ts";
import { shot } from "../../shots.ts";
import { builtinPacks } from "../../skin-pack.ts";

type Rgba = [number, number, number, number];

/** A computed colour (`rgb()`, `rgba()` or `color(srgb …)`), channels 0-1. */
function parse(css: string): Rgba {
  const srgb = css.match(/^color\(srgb ([\d.e-]+) ([\d.e-]+) ([\d.e-]+)(?: \/ ([\d.e-]+))?\)$/);
  if (srgb)
    return [Number(srgb[1]), Number(srgb[2]), Number(srgb[3]), srgb[4] ? Number(srgb[4]) : 1];
  const rgb = css.match(/^rgba?\(([\d.]+), ([\d.]+), ([\d.]+)(?:, ([\d.]+))?\)$/);
  if (rgb)
    return [
      Number(rgb[1]) / 255,
      Number(rgb[2]) / 255,
      Number(rgb[3]) / 255,
      rgb[4] ? Number(rgb[4]) : 1,
    ];
  throw new Error(`unparsed colour ${css}`);
}

/** WCAG 2.2 relative luminance (§ relative luminance definition). */
function luminance([r, g, b]: Rgba): number {
  const lin = (c: number): number => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

/** WCAG 2.2 contrast ratio. */
function contrast(fg: Rgba, bg: Rgba): number {
  const [a, b] = [luminance(fg), luminance(bg)].sort((x, y) => y - x);
  return (a + 0.05) / (b + 0.05);
}

/** Composite a translucent layer onto an opaque background. */
function over([r, g, b, opacity]: Rgba, [bgR, bgG, bgB]: Rgba): Rgba {
  return [
    opacity * r + (1 - opacity) * bgR,
    opacity * g + (1 - opacity) * bgG,
    opacity * b + (1 - opacity) * bgB,
    1,
  ];
}

const TRIGGER = '.settings-select-trigger[aria-labelledby~="settings-auto-away-label"]';
const LIST = ".settings-select-content";

describe("Auto-Away reads under every built-in skin", function () {
  this.timeout(900_000);
  const me: User = newUser("select");

  before(async () => {
    await createIdentity(browser, me);
    await openSettings(browser, "Appearance");
  });

  for (const pack of builtinPacks()) {
    it(`${pack.name}: the Auto-Away control and its options have opaque grounds and 4.5:1 contrast`, async () => {
      await applySkin(browser, me, pack.name);
      await (await byText(browser, ".form-tab", "Application")).click();
      const trigger = await shown(browser, TRIGGER);
      expect(await trigger.getTagName()).toBe("button");
      expect(await trigger.getAttribute("aria-haspopup")).toBe("listbox");
      expect(await trigger.getAttribute("aria-expanded")).toBe("false");
      const closed = await browser.execute((selector) => {
        const control = document.querySelector(selector);
        const value = control?.querySelector(".settings-select-value");
        if (!control || !value?.textContent?.trim()) throw new Error("Auto-Away value is missing");
        return {
          base: document.documentElement.dataset.skinBase,
          what: "Auto-Away",
          color: getComputedStyle(value).color,
          background: getComputedStyle(control).backgroundColor,
        };
      }, TRIGGER);
      await press(browser, trigger);
      const opened = await (async () => {
        await shown(browser, LIST);
        const listbox = await shown(browser, `${LIST} [role="listbox"]`);
        expect(await trigger.getAttribute("aria-expanded")).toBe("true");
        expect(await listbox.getAttribute("id")).toBeTruthy();
        expect(await trigger.getAttribute("aria-controls")).toBe(await listbox.getAttribute("id"));
        await shot(`${pack.file}-auto-away-options`);
        return browser.execute((selector) => {
          const list = document.querySelector(selector);
          if (!list) throw new Error("Auto-Away list is missing");
          const background = getComputedStyle(list).backgroundColor;
          const options = Array.from(list.querySelectorAll('[role="option"]'), (item) => {
            const style = getComputedStyle(item);
            return {
              what: item.textContent?.trim() ?? "",
              color: style.color,
              background: style.backgroundColor,
            };
          });
          return { background, options };
        }, LIST);
      })().finally(async () => {
        await browser.keys(Key.Escape);
        await gone(browser, LIST);
      });
      expect(await trigger.getAttribute("aria-expanded")).toBe("false");
      expect(["dark", "light"]).toContain(closed.base);
      expect(opened.options.length).toBeGreaterThan(1);
      const listGround = parse(opened.background);
      const wrong: string[] = [];
      if (listGround[3] !== 1)
        wrong.push(`Options list ground ${opened.background} is translucent`);
      const closedGround = parse(closed.background);
      if (closedGround[3] !== 1) wrong.push(`Auto-Away ground ${closed.background} is translucent`);
      const painted = [
        { ...closed, ground: closedGround },
        ...opened.options.map((option) => ({
          ...option,
          ground: over(parse(option.background), listGround),
        })),
      ];
      for (const p of painted) {
        const ratio = contrast(over(parse(p.color), p.ground), p.ground);
        if (ratio < 4.5) wrong.push(`${p.what}: contrast is ${ratio.toFixed(2)}:1`);
      }
      expect(wrong).toEqual([]);
    });
  }
});
