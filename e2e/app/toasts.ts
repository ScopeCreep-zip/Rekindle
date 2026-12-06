import type { Browser } from "webdriverio";

/** From now on, record in the page the text of every toast added (a toast dismisses itself, so it is counted as it appears). */
export async function recordToasts(browser: Browser): Promise<void> {
  await browser.execute(() => {
    const w = window as unknown as { __toasts?: string[] };
    const toasts: string[] = [];
    w.__toasts = toasts;
    const seen = new WeakSet<Element>();
    const note = (): void => {
      for (const t of Array.from(document.querySelectorAll(".toast-item"))) {
        if (seen.has(t)) continue;
        seen.add(t);
        toasts.push((t.textContent ?? "").trim());
      }
    };
    note();
    new MutationObserver(note).observe(document.body, { subtree: true, childList: true });
  });
}

/** Every toast added since `recordToasts`, by text. */
export async function toasts(browser: Browser): Promise<string[]> {
  return (await browser.execute(
    () => (window as unknown as { __toasts?: string[] }).__toasts ?? []
  )) as string[];
}
