import type { Browser } from "webdriverio";
import { waitForHandle } from "../walk/helpers.ts";

/** Inspect an app window while keeping the caller's current window selected afterward. */
export async function inWindow<T>(
  browser: Browser,
  match: (handle: string) => boolean,
  inspect: (handle: string) => Promise<T>,
  timeout: number
): Promise<T> {
  const previous = await browser.getWindowHandle();
  const handle = await waitForHandle(browser, match, timeout);
  await browser.switchToWindow(handle);
  try {
    return await inspect(handle);
  } finally {
    if (handle !== previous) await browser.switchToWindow(previous);
  }
}
