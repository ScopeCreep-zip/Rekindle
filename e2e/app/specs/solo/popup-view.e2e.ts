// Plan SK2-N4, 12c open (i): a pack popup with no views of its own (a rail
// whose tabs page the buddy list's views, StealthX's MainMenuPopup) shows
// the view the main window shows when it opens, not Friends. For each pack
// whose buddy-list popup lays tabs and no views (pack-roles
// `popupRailViews`), the main window is switched to each view the rail
// pages past its first, the popup is closed and opened again by its
// launcher, and its shown view (`data-skin-shown-view`) and selected tab
// must be the main window's.

import { browser, expect } from "@wdio/globals";
import { press, switchTo, WAIT_MS, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY, openPackPopup, openSettings } from "../../../walk/nav.ts";
import {
  applySkin,
  createIdentity,
  newUser,
  showSkinView,
  skinShown,
  type User,
} from "../../journeys.ts";
import { packsWhere, popupRailViews } from "../../pack-roles.ts";
import { shot } from "../../shots.ts";

const TREE = ":is(.skin-tree, .skin-reflow)";

/** The view the current window's skin tree shows (`data-skin-shown-view`), or "". */
async function shownViewHere(): Promise<string> {
  return (await browser.execute(
    (tree: string) => document.querySelector(tree)?.getAttribute("data-skin-shown-view") ?? "",
    TREE
  )) as string;
}

/** Whether the current window's tab for `view` draws its selected look. */
async function tabSelected(view: string): Promise<boolean> {
  return (await browser.execute(
    (v: string) =>
      Array.from(document.querySelectorAll<HTMLElement>(`[data-skin-role="tab:${v}"]`)).some(
        (t) => t.hasAttribute("data-selected") && t.checkVisibility()
      ),
    view
  )) as boolean;
}

/** Close the buddy list's open popup, if one is, by the displayed launcher that targets it. */
async function closePopup(): Promise<void> {
  await switchTo(browser, BUDDY);
  const open = (await browser.getWindowHandles()).find((h) => h.startsWith(`popup-${BUDDY}-`));
  if (!open) return;
  const name = open.slice(`popup-${BUDDY}-`.length);
  const launcher = (await browser.execute(
    (target: string) =>
      Array.from(document.querySelectorAll<HTMLElement>("[data-skin-popup-target]")).find(
        (el) => el.checkVisibility() && el.dataset.skinPopupTarget?.split(" ").includes(target)
      )?.dataset.skinNode ?? "",
    name
  )) as string;
  if (!launcher) throw new Error(`no displayed launcher closes the popup ${name}`);
  await press(browser, await browser.$(`[data-skin-node="${launcher}"]`));
  await waitUntil(
    async () => !(await browser.getWindowHandles()).includes(open),
    WAIT_MS,
    `pressing ${launcher} left the popup ${name} open`
  );
}

describe("a view-less pack popup shows the main window's view (SK2-N4)", function () {
  this.timeout(600_000);
  const me: User = newUser("popview");

  before(async () => {
    await createIdentity(browser, me);
    await openSettings(browser, "Appearance");
  });

  for (const pack of packsWhere((file) => popupRailViews(file).length > 1)) {
    it(`${pack.file}: the popup opens on the main window's view`, async () => {
      const href = await applySkin(browser, me, pack.name);
      await switchTo(browser, BUDDY);
      await skinShown(browser, href);
      // The first view the rail pages is its default; each other one is checked.
      for (const view of popupRailViews(pack.file).slice(1)) {
        await showSkinView(browser, view);
        await closePopup();
        expect(await shownViewHere()).toBe(view);
        if (!(await openPackPopup(browser))) throw new Error(`${pack.file}: no popup to open`);
        await waitUntil(
          async () => (await shownViewHere()) === view,
          WAIT_MS,
          `${pack.file}: the reopened popup does not show the main window's ${view}`
        );
        expect(await tabSelected(view)).toBe(true);
        await shot(`${pack.file}-popup-view-${view}`);
        await closePopup();
      }
    });
  }
});
