import { browser, expect } from "@wdio/globals";
import { byText, gone, Key, present, press, shown, switchTo } from "../../../walk/helpers.ts";
import { BUDDY, openPackPopup, openSettings } from "../../../walk/nav.ts";
import { createIdentity, newUser } from "../../journeys.ts";
import { applySkin } from "../../journeys_skins.ts";
import { shot } from "../../shots.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { layAuthored } from "../../windows.ts";

async function openPackMenu(menu: "file" | "tool" | "help", node?: string): Promise<void> {
  const action = `[data-skin-action="menu:${menu}"]`;
  const selector = node ? `${action}[data-skin-node="${node}"]` : action;
  if (!(await present(browser, selector))) await openPackPopup(browser, selector);
  const target = await shown(browser, selector);
  const hit = await browser.execute((selector) => {
    const control = document.querySelector(selector);
    if (!control) return false;
    const { left, top, width, height } = control.getBoundingClientRect();
    return !!document.elementFromPoint(left + width / 2, top + height / 2)?.closest(selector);
  }, selector);
  expect(hit).toBe(true);
  if (menu === "file") expect(await target.getAttribute("aria-label")).toBe("Rekindle");
  await press(browser, target);
  await shown(browser, ".menu-dropdown");
}

async function openCascade(title: string, item?: string): Promise<void> {
  const trigger = await byText(browser, ".menu-cascade", title);
  expect(await trigger.getAttribute("aria-expanded")).toBe("false");
  await press(browser, trigger);
  expect(await trigger.getAttribute("aria-expanded")).toBe("true");
  if (item) await byText(browser, ".menu-dropdown-item", item);
}

async function closeMenu(): Promise<void> {
  if (await present(browser, '.menu-cascade[aria-expanded="true"]')) {
    await browser.keys(Key.Escape);
  }
  await browser.keys(Key.Escape);
  await gone(browser, ".menu-dropdown");
}

describe("classic menu cascades in pack chrome", function () {
  this.timeout(240_000);
  const me = newUser("skinmenus");

  before(async () => {
    await createIdentity(browser, me);
  });

  async function showPack(file: string): Promise<void> {
    const pack = builtinPacks().find((pack) => pack.file === file);
    if (!pack) throw new Error(`no built-in pack ${file}`);
    await openSettings(browser, "Appearance");
    await applySkin(browser, me, pack.name);
    await switchTo(browser, BUDDY);
    await layAuthored(browser, `${file} main menu`);
  }

  for (const { file } of builtinPacks()) {
    it(`${file}: opens Rekindle and Tools cascades from the chrome`, async () => {
      await showPack(file);
      await openPackMenu("file");
      await openCascade("Account", "Privacy");
      await shot(`${file}-rekindle-cascade`);
      // Add Friend has exactly one owner. On packs that draw the button, its
      // action lives on that control. Otherwise it lives in the Friends cascade.
      await closeMenu();
      const authoredAdd = '[data-skin-action="addFriend"]';
      if (await present(browser, authoredAdd)) {
        expect(await (await shown(browser, authoredAdd)).isDisplayed()).toBe(true);
        await openPackMenu("file");
        if (await present(browser, '[data-menu-id="file.friends"]')) {
          await openCascade("Friends");
        }
        expect(await present(browser, '[data-menu-id="file.friends.addFriend"]')).toBe(false);
      } else {
        await openPackMenu("file");
        await openCascade("Friends", "Add Friend…");
        await shot(`${file}-friends-cascade`);
      }
      await closeMenu();
      await openPackMenu("tool");
      await openCascade("Skin", "Skins");
      await shot(`${file}-tools-cascade`);
      await closeMenu();
    });
  }

  it("xSLIMFIRE: all three menu titles can be pressed", async () => {
    await showPack("xslimfire");
    for (const [menu, node, label] of [
      ["file", "FileMenu", "Profile"],
      ["tool", "ToolsMenu", "Options"],
      ["help", "HelpMenu", "Documentation"],
    ] as const) {
      await openPackMenu(menu, node);
      await byText(browser, ".menu-dropdown-item", label);
      await closeMenu();
    }
  });
});
