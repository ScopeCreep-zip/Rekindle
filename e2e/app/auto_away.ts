// Turning a test identity's auto-away off (moved from journeys.ts by topic,
// with the notices the change raised kept for a failure's text).

import type { Browser } from "webdriverio";
import { NET_WAIT_MS, resolveIntent, waitUntil } from "../walk/helpers.ts";
import { chooseSetting, closeSettings, openSettings, settingShown } from "../walk/nav.ts";
import type { User } from "./user.ts";

/** Settings > Application's auto-away select (ApplicationTab.tsx). */
const AUTO_AWAY = "settings-auto-away-label";

type Noticed = Window & { __notices?: string[]; __noticeObserver?: MutationObserver };

/**
 * Record, from now, every toast and review the window shows (its words,
 * with ms since armed): a toast leaves after 4 s, so a failure read at the
 * end of a wait missed it.
 */
async function watchNotices(b: Browser): Promise<void> {
  await b.execute(() => {
    const w = window as Noticed;
    w.__noticeObserver?.disconnect();
    const seen: string[] = [];
    w.__notices = seen;
    const start = performance.now();
    const note = (): void => {
      for (const el of Array.from(
        document.querySelectorAll<HTMLElement>(".toast-message, .intent-dialog")
      )) {
        const text = `${el.classList.contains("toast-message") ? "toast" : "review"} "${(el.textContent ?? "").trim().replace(/\s+/g, " ").slice(0, 160)}"`;
        if (!seen.some((s) => s.endsWith(text)))
          seen.push(`${Math.round(performance.now() - start)}ms ${text}`);
      }
    };
    const observer = new MutationObserver(note);
    observer.observe(document.body, { subtree: true, childList: true, characterData: true });
    w.__noticeObserver = observer;
    note();
  });
}

/** What `watchNotices` recorded, for a failure's text. */
async function noticesSeen(b: Browser): Promise<string> {
  return (await b.execute(() => {
    const w = window as Noticed;
    w.__noticeObserver?.disconnect();
    return (w.__notices ?? []).join(" | ") || "no toast or review shown";
  })) as string;
}

/**
 * Turn `user`'s auto-away off (Settings > Application > "Disabled", the
 * stored 0 the Host's idle stage reads as off: host/idle.rs). Idle is the
 * OS's input idle, which WebDriver input does not reset, so with nobody at
 * the machine every identity would go Away after the default 10 minutes
 * and presence checks would race it (lead, PR1 trace). Read back after
 * reopening Settings, so the stored value is what holds.
 */
export async function autoAwayOff(b: Browser, user: User): Promise<void> {
  await openSettings(b, "Application");
  await watchNotices(b);
  await chooseSetting(b, AUTO_AWAY, "Disabled");
  // The change is the Host's once it answers: the select shows the stored
  // value only from that answer (handleSetAutoAway). Its review can come
  // late under load, and Settings closed before it is answered drops the
  // change (Linux skc: "10 minutes" read back on one display of two), so
  // the review is answered whenever it appears, until the Host's answer
  // shows; never a fixed window for the review to appear in. A refusal
  // shows as a toast (handleSetAutoAway), recorded with any review's words.
  await waitUntil(
    async () => {
      if (await (await b.$(".intent-dialog")).isDisplayed().catch(() => false)) {
        await resolveIntent(b, { passphrase: user.passphrase, appearMs: 1_000 });
        return false;
      }
      return (await settingShown(b, AUTO_AWAY)) === "Disabled";
    },
    NET_WAIT_MS,
    ""
  ).catch(async () => {
    throw new Error(
      `${user.displayName}'s auto-away change got no answer from the Host (the select never showed Disabled); shown meanwhile: ${await noticesSeen(b)}`
    );
  });
  await closeSettings(b);
  await openSettings(b, "Application");
  await waitUntil(
    async () => (await settingShown(b, AUTO_AWAY)) === "Disabled",
    NET_WAIT_MS,
    `${user.displayName}'s auto-away did not read back Disabled`
  );
  await closeSettings(b);
}
