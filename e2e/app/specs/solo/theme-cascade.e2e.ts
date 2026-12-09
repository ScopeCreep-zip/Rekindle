import { browser, expect } from "@wdio/globals";
import { press, resolveIntent, shown, switchTo, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY } from "../../../walk/nav.ts";
import { createIdentity, newUser } from "../../journeys.ts";
import { LINKED_SHEET } from "../../journeys_skins.ts";
import { shot } from "../../shots.ts";

const accessible = '[data-menu-id="tools.skin.builtin:symbiosis-access"][role="menuitemradio"]';
const checked = '[data-menu-id="skin"] [role="menuitemradio"][aria-checked="true"]';

async function openThemes(): Promise<void> {
  await press(browser, await shown(browser, '[data-skin-action="menu:tool"]'));
  const cascade = await shown(browser, '[data-menu-id="tools.skin"]');
  await browser.execute((el) => (el as HTMLElement).focus(), cascade);
  await browser.keys("ArrowRight");
  await shown(browser, checked);
}

describe("Skin menu theme cascade", () => {
  it("selects the accessible theme and serves exactly one checked option after applying it", async () => {
    const user = newUser("theme-menu");
    await createIdentity(browser, user);
    await switchTo(browser, BUDDY);
    const before = await browser.execute(LINKED_SHEET);
    await openThemes();
    expect(await (await shown(browser, accessible)).getAttribute("aria-checked")).toBe("false");
    await press(browser, await shown(browser, accessible));
    await resolveIntent(browser, { passphrase: user.passphrase });
    await waitUntil(
      async () => {
        const href = await browser.execute(LINKED_SHEET);
        return !!href && href !== before;
      },
      30_000,
      "the accessible theme stylesheet did not apply"
    );
    await openThemes();
    expect(await browser.$$(checked)).toHaveLength(1);
    expect(await (await shown(browser, accessible)).getAttribute("aria-checked")).toBe("true");
    await shot("theme-cascade-accessible-checked");
  });
});
