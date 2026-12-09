import { browser, expect } from "@wdio/globals";
import { gone, NET_WAIT_MS, press, shown, switchTo, typeInto, waitUntil } from "../walk/helpers.ts";
import { seesMessage, type User } from "./journeys.ts";
import { shot } from "./shots.ts";

export async function expectChatFrameSeams(): Promise<void> {
  const geometry = await browser.execute(() => {
    const node = (id: string) =>
      document.querySelector(`[data-skin-node="${id}"]`)?.getBoundingClientRect();
    const title = node("ChatMainTitleBar");
    const middle = node("ChatMiddle");
    const bottom = node("ChatBottom");
    const area = node("ChatArea");
    const edit = node("ChatEdit");
    const field = document.querySelector(".message-input-field")?.getBoundingClientRect();
    if (!title || !middle || !bottom || !area || !edit || !field) return null;
    return {
      topGap: Math.round(middle.top - title.bottom),
      bottomGap: Math.round(bottom.top - middle.bottom),
      composerGap: Math.round(edit.top - area.bottom),
      composerInset: Math.round(bottom.top - edit.bottom),
      composerFits: field.height >= 24 && field.top >= edit.top - 1 && field.bottom <= edit.bottom + 1,
    };
  });
  expect(geometry).toEqual({
    topGap: 0,
    bottomGap: 0,
    composerGap: 1,
    composerInset: 6,
    composerFits: true,
  });
}

export async function totalChaosChat(
  handle: string,
  kind: "dm" | "group",
  user: User
): Promise<void> {
  if (kind !== "dm") return;

  const popup = `popup-${handle}-ChatInfoPopup`;
  const toggle = '[data-skin-popup-target~="ChatInfoPopup"]';
  await press(browser, await shown(browser, toggle));
  await switchTo(browser, popup, NET_WAIT_MS);
  await shown(browser, '[data-skin-role="infoView"] .infoview-section', NET_WAIT_MS);
  await shot("total-chaos-dm-infoview");
  await press(browser, await shown(browser, toggle));
  await waitUntil(
    async () => !(await browser.getWindowHandles()).includes(popup),
    NET_WAIT_MS,
    "Total Chaos's InfoView popup stayed open"
  );
  await switchTo(browser, handle);
  await gone(browser, ".skin-load-error");
  const reply = "Total Chaos reply from the framed composer";
  await typeInto(await shown(browser, ".message-input-field"), reply);
  await press(browser, await shown(browser, '[data-skin-role="slot:chatSend"] button[aria-label="Send"]'));
  await seesMessage(browser, user, reply);
  await shot("total-chaos-dm-sent");
}
