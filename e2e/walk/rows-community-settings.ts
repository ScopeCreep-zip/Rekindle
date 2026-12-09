import type { Browser } from "webdriverio";
import { byText, gone, present, shown, WAIT_MS, waitUntil } from "./helpers.ts";

export async function openCommunitySettings(b: Browser, tab: string): Promise<void> {
  if (!(await present(b, ".modal-container .form-tabs"))) {
    await (await shown(b, '[title="Community Settings"]')).click();
    await shown(b, ".modal-container .form-tabs");
  }
  await (await byText(b, ".modal-container .form-tab", tab)).click();
  await waitUntil(
    async () => (await (await b.$(".modal-container .form-tab-active")).getText()).trim() === tab,
    WAIT_MS,
    `${tab} tab not active`
  );
}

export async function closeCommunityModal(b: Browser): Promise<void> {
  if (await present(b, ".modal-container .modal-close-btn")) {
    await (await shown(b, ".modal-container .modal-close-btn")).click();
    await gone(b, ".modal-container").catch(async (e: Error) => {
      // Name what is still open (walk 20 M87: four close buttons matched).
      const open = await b.execute(() =>
        Array.from(document.querySelectorAll(".modal-container"))
          .filter((m) => (m as HTMLElement).offsetParent !== null)
          .map((m) => m.querySelector("h2, h3, .modal-title")?.textContent?.trim() ?? "(untitled)")
          .join(" | ")
      );
      throw new Error(`${e.message} (open: ${open})`);
    });
  }
}
