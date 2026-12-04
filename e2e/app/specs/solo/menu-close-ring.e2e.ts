// Linux #83 (states, finding 1): with every menu closed, focus rings stayed
// drawn on Help and the status arrow in six packs. A menu opened and closed
// by a press puts focus back on its title (WAI-ARIA menu pattern) without a
// ring (focus_visible.ts `data-focus-quiet`, 00-focus.css); a closed menu
// leaves no focusable item behind. In every built-in pack, for the status
// arrow and the first menu title: press it open, press it shut, then no
// element draws a ring, and the next Tab draws a ring (WCAG 2.4.7).

import { browser, expect } from "@wdio/globals";
import { Key } from "webdriverio";
import { gone, press, shown, switchTo, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY, closeSettings, openSettings, SETTINGS } from "../../../walk/nav.ts";
import { createIdentity, newUser, type User } from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { shot } from "../../shots.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { layAuthored } from "../../windows.ts";

const TITLES = {
  status: '.skin-tree [data-skin-role="statusList"]',
  menu: '.skin-tree [data-skin-action^="menu:"]',
};

/** Every element drawing an outline ring, with whether it is the focus. */
const RINGS = () =>
  Array.from(document.querySelectorAll<HTMLElement>("body *"))
    .filter((e) => {
      const s = getComputedStyle(e);
      // A disabled control's refusal outline is no focus ring.
      return (
        s.outlineStyle !== "none" &&
        s.outlineStyle !== "dashed" &&
        Number.parseFloat(s.outlineWidth) > 0 &&
        e.getBoundingClientRect().width > 0
      );
    })
    .map(
      (e) =>
        `${e.tagName.toLowerCase()}.${e.className} node=${e.dataset.skinNode ?? ""} focus=${e === document.activeElement} visible=${e.matches(":focus-visible")}`
    );

/** Focusable elements inside a menu that is not shown (a closed menu's items). */
const CLOSED_ITEMS = () =>
  Array.from(document.querySelectorAll<HTMLElement>('[role="menu"]'))
    .filter((m) => m.getBoundingClientRect().width === 0 || m.closest("[hidden]"))
    .flatMap((m) =>
      Array.from(
        m.querySelectorAll<HTMLElement>(
          'button, [tabindex]:not([tabindex="-1"]), [role="menuitem"]'
        )
      )
    )
    .filter((e) => e.tabIndex >= 0)
    .map((e) => `${e.tagName.toLowerCase()}.${e.className}`);

async function menuShown(): Promise<boolean> {
  return waitUntil(
    async () =>
      await browser
        .$('[role="menu"]')
        .isDisplayed()
        .catch(() => false),
    5_000,
    ""
  ).then(
    () => true,
    () => false
  );
}

describe("a menu opened and closed by a press leaves no focus ring (Linux #83)", function () {
  this.timeout(1_800_000);
  const me: User = { ...newUser("mring"), displayName: "Ari" };

  before(async () => {
    await createIdentity(browser, me);
  });

  for (const pack of builtinPacks()) {
    it(`${pack.file}: status arrow and menu title`, async () => {
      await openSettings(browser, "Appearance");
      const href = await applySkin(browser, me, pack.name);
      await switchTo(browser, SETTINGS);
      await closeSettings(browser);
      await switchTo(browser, BUDDY);
      await skinShown(browser, href);
      if (!(await layAuthored(browser, `${pack.file} menu ring`))) return;
      const seen: Record<string, unknown> = {};
      for (const [what, sel] of Object.entries(TITLES)) {
        const title = await browser.$(sel);
        if (!(await title.isExisting())) continue;
        await press(browser, await shown(browser, sel));
        if (!(await menuShown())) {
          seen[what] = "menu did not open";
          continue;
        }
        await press(browser, await shown(browser, sel));
        await gone(browser, '[role="menu"]');
        await browser.pause(200);
        const rings = (await browser.execute(RINGS)) as string[];
        const closed = (await browser.execute(CLOSED_ITEMS)) as string[];
        await shot(`${pack.file}-${what}-closed`);
        // The keyboard brings a ring back: Tab's focus draws one.
        await browser.keys(Key.Tab);
        const keyed = (await browser.execute(() => {
          const a = document.activeElement as HTMLElement | null;
          return (
            !!a &&
            a !== document.body &&
            a.matches(":focus-visible") &&
            !a.hasAttribute("data-focus-quiet") &&
            getComputedStyle(a).outlineStyle !== "none"
          );
        })) as boolean;
        seen[what] = { rings, closed, keyed };
        console.log(`[mring] ${pack.file} ${what}: ${JSON.stringify(seen[what])}`);
      }
      for (const [what, got] of Object.entries(seen)) {
        expect({ pack: pack.file, what, got }).toEqual({
          pack: pack.file,
          what,
          got: { rings: [], closed: [], keyed: true },
        });
      }
    });
  }
});
