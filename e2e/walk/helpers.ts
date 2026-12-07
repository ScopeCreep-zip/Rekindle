// Plan E7.13: driving helpers for the walk. The embedded server's element
// click is `el.click()` (platform/exec_element.rs), which never fires
// pointer events, so Kobalte triggers and menu items (opened and selected
// on pointerdown/pointerup) are pressed through W3C pointer actions
// instead (platform/pointer_input.rs synthesises the full sequence).

import { type Browser, Key } from "webdriverio";
import { errorMessage } from "../../src/utils/error.ts";

type El = Awaited<ReturnType<Browser["$"]>>;

export const WAIT_MS = 10_000;
export const NET_WAIT_MS = 120_000;

/** The skin portals the channel composer into its edit slot. The label
 * distinguishes it from a thread reply, which can be open beside it. */
export const CHANNEL_COMPOSER = 'textarea.message-input-field[aria-label^="Message #"]';

/**
 * The network indicator's state label ("Connected", NetworkIndicator.tsx).
 * Not `.network-indicator span`: while the media route is pending a second
 * span, `.network-voice-note`, shows beside it ("Voice connecting..."), and
 * webdriverio's strict `$` then throws, which a waitUntil swallows, so a
 * wait for "Connected" also waited for the voice note to go (VI1; a likely
 * part of the slow community starts).
 */
export const NETWORK_LABEL = ".network-indicator > span:not(.network-voice-note)";

export class Skip extends Error {}

/** OwnRecordsWait.tsx's text while our identity's records are pending (plan E2.5 FC3). */
const PUBLISHING = "Publishing your identity…";
/** How OwnRecordsWait.tsx's alert starts when publishing failed. */
const PUBLISH_FAILED = "Your identity could not be published";

/**
 * The own-records wait this window shows (FC3, OwnRecordsWait.tsx, and the
 * Public Key tab's own "Publishing your identity…" before its code): the
 * failure's text if publishing failed, else the wait's text while it
 * shows, else "".
 */
async function ownRecordsNote(b: Browser): Promise<string> {
  return (await b.execute(
    (waitText: string, failed: string) => {
      const visible = (e: Element) => (e as HTMLElement).offsetParent !== null;
      const text = (e: Element) => (e.textContent ?? "").replace(/\s+/g, " ").trim();
      const alert = Array.from(document.querySelectorAll('[role="alert"]')).find(
        (e) => visible(e) && text(e).startsWith(failed)
      );
      if (alert) return text(alert);
      const wait = Array.from(document.querySelectorAll('[role="status"]')).find(
        (e) => visible(e) && text(e).startsWith(waitText)
      );
      return wait ? text(wait) : "";
    },
    PUBLISHING,
    PUBLISH_FAILED
  )) as string;
}

/**
 * Wait until this window no longer says our identity is being published
 * (FC3: records are held ~15–25 s after a fresh start). A failed publish
 * fails at once with its reason; a wait that outlasts the network bound
 * fails quoting what the window still says. `what` names the step.
 */
export async function untilPublished(b: Browser, what: string): Promise<void> {
  let deadline = Date.now() + NET_WAIT_MS;
  const late = claimLateReviews(b);
  try {
    for (;;) {
      deadline += await answerLateReviews(late);
      const note = await ownRecordsNote(b);
      if (note.startsWith(PUBLISH_FAILED)) throw new Error(`${what}: ${note}`);
      if (note === "") return;
      if (Date.now() >= deadline)
        throw new Error(`${what}: after ${NET_WAIT_MS / 1000} s the window still says "${note}"`);
      await sleep(250);
    }
  } finally {
    releaseLateReviews(late);
  }
}

export function sleep(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}

export const MOD_KEY = process.platform === "darwin" ? Key.Command : Key.Ctrl;
export { Key };

/**
 * `text` as an XPath string literal, whitespace collapsed as normalize-space
 * reads it: XPath 1.0 has no escape, so a value holding a double quote (a
 * device named USB "Studio", a skin name) is joined with concat().
 */
export function xpathString(text: string): string {
  const parts = text
    .replace(/\s+/g, " ")
    .trim()
    .split('"')
    .map((part) => `"${part}"`);
  return parts.length === 1 ? parts[0] : `concat(${parts.join(`, '"', `)})`;
}

/**
 * The first displayed match of `selector`, once one is. Reads every match,
 * as `present()` does: webdriverio 10's `$` throws on a second match (walk
 * 20: `.skin-row` matched every listed skin).
 */
export async function shown(b: Browser, selector: string, timeout = WAIT_MS): Promise<El> {
  let deadline = Date.now() + timeout;
  const late = claimLateReviews(b);
  try {
    while (true) {
      deadline += await answerLateReviews(late);
      for (const el of await b.$$(selector)) {
        if (await displayedNow(el)) return el as unknown as El;
      }
      if (Date.now() >= deadline) throw new Error(`${selector} not displayed after ${timeout} ms`);
      await sleep(100);
    }
  } finally {
    releaseLateReviews(late);
  }
}

/** Once no match of `selector` is displayed (every match read, as `shown`). */
export async function gone(b: Browser, selector: string, timeout = WAIT_MS): Promise<void> {
  await waitUntil(
    async () => !(await present(b, selector)),
    timeout,
    `${selector} still displayed after ${timeout} ms`
  );
}

/**
 * Whether any match of `selector` is displayed. webdriverio 10's `$` is
 * strict and throws on a second match (walk 18: B61 once the peer joined the
 * member list, two `.member-item`s), so this reads every match.
 */
export async function present(b: Browser, selector: string): Promise<boolean> {
  for (const el of await b.$$(selector)) if (await displayedNow(el)) return true;
  return false;
}

/**
 * Whether `el`, one match of a `$$` read, is displayed now; a match the page
 * re-rendered away between the read and this call is not (Linux #83: a skin
 * switch re-creates the tree, and `isDisplayed` on the old element threw
 * "stale element reference" in branding). The caller's loop reads `$$` again.
 */
async function displayedNow(el: { isDisplayed(): Promise<boolean> }): Promise<boolean> {
  try {
    return await el.isDisplayed();
  } catch (e) {
    if (/stale element|not attached to the page/i.test(errorMessage(e))) return false;
    throw e;
  }
}

/**
 * Run every finite CSS animation in the page to its end state, as
 * Playwright's `animations: "disabled"` does. The walk's windows sit behind
 * other windows, where WebKit reports `visibilityState` "hidden" and its
 * animation clock stands still: a new message's `fade-in`
 * (animations.css:35-37, MessageBubble.tsx:136) stayed at currentTime 0 and
 * opacity 0, so webdriverio's isDisplayed (opacity checked) said false for a
 * message in the list (probe of M42, 2026-11-17). A window a user looks at
 * runs the 0-to-1 fade itself.
 */
export async function settleAnimations(b: Browser): Promise<void> {
  await b.execute(() => {
    for (const a of document.getAnimations()) {
      if (a.effect?.getComputedTiming().iterations !== Infinity) a.finish();
    }
  });
}

/** First displayed element under `selector` whose visible text contains `text`. */
export async function byText(
  b: Browser,
  selector: string,
  text: string,
  timeout = WAIT_MS
): Promise<El> {
  let deadline = Date.now() + timeout;
  const late = claimLateReviews(b);
  try {
    while (Date.now() < deadline) {
      deadline += await answerLateReviews(late);
      await settleAnimations(b);
      for (const el of await b.$$(selector)) {
        if ((await el.isDisplayed()) && (await el.getText()).includes(text))
          return el as unknown as El;
      }
      await sleep(200);
    }
  } finally {
    releaseLateReviews(late);
  }
  throw new Error(`no ${selector} containing "${text}" after ${timeout} ms`);
}

/**
 * A pointer press dispatched in the page (pointerdown, mousedown, pointerup,
 * mouseup, click): Kobalte's menu triggers open on pointerdown, which the
 * server's element click does not send, and its W3C pointer actions timed
 * out as async scripts in the first walk (2026-11-17).
 */
export async function press(b: Browser, el: El): Promise<void> {
  // The page's own scrollIntoView, not webdriverio's: its version
  // (webdriverio 10.1.0 build/node.js:13730) waits for two stable
  // requestAnimationFrame callbacks in an async script, and a window behind
  // another (the buddy list while Settings is open) runs no frames, so every
  // press stalled to the 60 s script timeout ("execute/async" in walk 4).
  await b.execute(
    (node: HTMLElement) => {
      node.scrollIntoView({ block: "center" });
      const r = node.getBoundingClientRect();
      const at = {
        bubbles: true,
        cancelable: true,
        composed: true,
        clientX: r.x + r.width / 2,
        clientY: r.y + r.height / 2,
        button: 0,
      };
      const pointer = { ...at, pointerId: 1, pointerType: "mouse", isPrimary: true };
      node.dispatchEvent(new PointerEvent("pointerdown", { ...pointer, buttons: 1 }));
      node.dispatchEvent(new MouseEvent("mousedown", { ...at, buttons: 1 }));
      node.dispatchEvent(new PointerEvent("pointerup", pointer));
      node.dispatchEvent(new MouseEvent("mouseup", at));
      node.dispatchEvent(new MouseEvent("click", at));
    },
    el as unknown as HTMLElement
  );
}

/** The server synthesises no `dblclick`, so it is dispatched in the page. */
export async function doubleClick(b: Browser, el: El): Promise<void> {
  await b.execute(
    (node: HTMLElement) => {
      node.dispatchEvent(
        new MouseEvent("dblclick", { bubbles: true, cancelable: true, detail: 2 })
      );
    },
    el as unknown as HTMLElement
  );
}

export async function typeInto(el: El, text: string): Promise<void> {
  await el.click();
  await el.clearValue();
  await el.addValue(text);
}

/**
 * Type `text` into a MessageInput textarea and send it with Enter, failing
 * at the step that stops: the text missing from the field after typing, or
 * the field still holding it after Enter (MessageInput.tsx onKeyDown clears
 * it once the send handler took the text).
 */
export async function typeAndSend(b: Browser, selector: string, text: string): Promise<void> {
  // A chat composer says "Publishing your identity…" above it while our
  // records are pending (FC3): send once they are held.
  await untilPublished(b, selector);
  const field = await shown(b, selector);
  // A composer may be disabled while its conversation's send state settles
  // (MessageInput: every control disabled with the Host's reason, never
  // hidden). It is written to only once it is enabled and writable: a field
  // that stays refused fails with the Host's served reason, never typed into
  // (skins -wl on 724d6fe55: the group composer was still disabled just
  // after its first message was seen).
  let reason = "";
  await waitUntil(
    async () => {
      const state = (await b.execute(
        (el: HTMLInputElement | HTMLTextAreaElement) => {
          const described = (el.getAttribute("aria-describedby") ?? "")
            .split(/\s+/)
            .map((id) => document.getElementById(id)?.textContent?.trim() ?? "")
            .filter(Boolean)
            .join(" ");
          return {
            writable: !el.disabled && !el.readOnly && el.getAttribute("aria-disabled") !== "true",
            reason: el.getAttribute("aria-description") ?? described,
          };
        },
        field as unknown as HTMLInputElement
      )) as { writable: boolean; reason: string };
      reason = state.reason;
      return state.writable;
    },
    NET_WAIT_MS,
    ""
  ).catch(() => {
    throw new Error(`${selector} stayed disabled: ${reason || "no reason served"}`);
  });
  await typeInto(field, text);
  await waitUntil(
    async () => (await field.getValue()) === text,
    WAIT_MS,
    `${selector} does not hold the typed text`
  );
  await b.keys("Enter");
  await waitUntil(
    async () => (await field.getValue()) === "",
    WAIT_MS,
    `${selector} kept the text after Enter: the send handler did not take it`
  );
}

export async function waitUntil(
  cond: () => Promise<boolean>,
  timeout: number,
  msg: string
): Promise<void> {
  let deadline = Date.now() + timeout;
  const late = claimLateReviews();
  try {
    while (Date.now() < deadline) {
      deadline += await answerLateReviews(late);
      if (await cond().catch(() => false)) return;
      await sleep(250);
    }
  } finally {
    releaseLateReviews(late);
  }
  throw new Error(msg);
}

export async function waitForHandle(
  b: Browser,
  match: (h: string) => boolean,
  timeout = WAIT_MS
): Promise<string> {
  let found = "";
  await waitUntil(
    async () => {
      found = (await b.getWindowHandles()).find(match) ?? "";
      return found !== "";
    },
    timeout,
    `no window handle matched after ${timeout} ms`
  );
  return found;
}

/**
 * The label of community `name`'s window: `community-` and the first 16
 * characters of its anchor (src-tauri window_labels::community_label), read
 * from the Host's community list. A window keeps its label across a close
 * and re-open, so a re-open is found by label, never as a new handle.
 * Run from a window whose page can call the Host (the buddy list).
 */
export async function communityWindowLabel(b: Browser, name: string): Promise<string> {
  let label = "";
  await waitUntil(
    async () => {
      const anchor = (await b.execute(async (n: string) => {
        const w = window as unknown as {
          __TAURI_INTERNALS__?: { invoke: (cmd: string) => Promise<unknown> };
        };
        const done = (await w.__TAURI_INTERNALS__?.invoke("get_communities")) as
          | { value: { anchor: string; name: string }[] }
          | undefined;
        return done?.value.find((c) => c.name === n)?.anchor ?? "";
      }, name)) as string;
      label = anchor ? `community-${Array.from(anchor).slice(0, 16).join("")}` : "";
      return label !== "";
    },
    NET_WAIT_MS,
    `the Host lists no community named ${name.slice(0, 24)}`
  );
  return label;
}

export async function switchTo(b: Browser, label: string, timeout = WAIT_MS): Promise<void> {
  await waitForHandle(b, (h) => h === label, timeout);
  await b.switchToWindow(label);
}

export type IntentOutcome = "none" | "committed" | "cancelled";

/**
 * A review a caller allowed for that had not shown when its window closed.
 * The Host raises a review when the command reaches it, and that can take
 * longer than any fixed wait (a skin import's review showed 2.5 to 4.6 s
 * after the click on an idle machine, and later under load). The waits in
 * this module (`shown`, `byText`, `waitUntil`, `untilPublished`) answer it
 * when it shows, as the caller would have.
 *
 * It is answered only by the waits that follow the command, the ones for
 * its outcome: a wait claims the reviews pending when it starts (its own
 * browser's, or all of them when it has no browser of its own), and a
 * review is dropped when the last wait that claimed it ends. Waits that run
 * side by side, or one inside another, each keep it until all are done. So
 * a review a later step raises on purpose is never answered for it. Each
 * test starts with none pending.
 */
interface LateReview {
  b: Browser;
  /** The window the command was sent from, where its review opens. */
  handle: string;
  passphrase: string;
  cancel: boolean;
  /** The window `resolveIntent` gave it, for the log. */
  waitedMs: number;
  askedAt: number;
  /** The running waits that claimed it. */
  claims: number;
  /** A wait is looking at it now: no other wait may answer it too. */
  busy: boolean;
}

const lateReviews: LateReview[] = [];

/** How long after its command a review is still answered. */
const LATE_REVIEW_MS = NET_WAIT_MS;

function dropLateReviews(mine: readonly LateReview[]): void {
  for (const late of mine) {
    const at = lateReviews.indexOf(late);
    if (at >= 0) lateReviews.splice(at, 1);
  }
}

/** Forget every pending late review: a test starts with none (base.conf.ts `beforeTest`). */
export function forgetLateReviews(): void {
  lateReviews.length = 0;
}

/** The late reviews a wait starting now may answer: `b`'s, or all without a browser. */
function claimLateReviews(b?: Browser): LateReview[] {
  const mine = lateReviews.filter((late) => b === undefined || late.b === b);
  for (const late of mine) late.claims += 1;
  return mine;
}

/** A wait ended: a review no running wait still claims is dropped. */
function releaseLateReviews(mine: readonly LateReview[]): void {
  for (const late of mine) late.claims -= 1;
  dropLateReviews(mine.filter((late) => late.claims <= 0));
}

/** Leave a review that hasn't shown yet for the caller's next wait to answer. */
async function rememberLateReview(
  b: Browser,
  opts: { passphrase: string; cancel?: boolean },
  waitedMs: number,
  askedAt: number
): Promise<void> {
  const handle = await b.getWindowHandle().catch(() => "");
  if (handle === "") return;
  lateReviews.push({
    b,
    handle,
    passphrase: opts.passphrase,
    cancel: opts.cancel ?? false,
    waitedMs,
    askedAt,
    claims: 0,
    busy: false,
  });
}

/**
 * Answer any of `mine` that has now shown in the window its caller was in.
 * Answers how long the answering took, which the calling wait adds to its
 * deadline: the outcome it waits for could not come before the answer.
 */
async function answerLateReviews(mine: readonly LateReview[]): Promise<number> {
  if (mine.length === 0) return 0;
  let spent = 0;
  for (const late of mine) {
    // Taken before the first await, so two waits never answer one review.
    if (late.busy || !lateReviews.includes(late)) continue;
    late.busy = true;
    try {
      if (Date.now() - late.askedAt > LATE_REVIEW_MS) {
        dropLateReviews([late]);
        continue;
      }
      const here = await late.b.getWindowHandle().catch(() => "");
      if (here !== late.handle) continue;
      const dialog = await late.b.$(".intent-dialog");
      if (!(await dialog.isDisplayed().catch(() => false))) continue;
      dropLateReviews([late]);
      const started = Date.now();
      const outcome = await resolveIntent(late.b, {
        passphrase: late.passphrase,
        cancel: late.cancel,
        appearMs: 0,
        late: false,
      });
      spent += Date.now() - started;
      console.log(
        `[intent] a review shown ${started - late.askedAt} ms after its command (window allowed ${late.waitedMs} ms) was answered late: ${outcome}`
      );
    } finally {
      late.busy = false;
    }
  }
  return spent;
}

/**
 * ADR 0019: a reviewed command shows the `IntentDialog`
 * (components/common/IntentDialog.tsx). When it appears, either cancel it
 * or give the proof it asks for (acknowledge box, typed subject, or
 * passphrase) and commit.
 *
 * `appearMs` is how long this call waits for the review. A review that
 * shows after it is still answered by this module's later waits, unless
 * `late` is false (a caller asserting that no review is raised, or timing
 * one itself).
 */
export async function resolveIntent(
  b: Browser,
  opts: { passphrase: string; cancel?: boolean; appearMs?: number; late?: boolean }
): Promise<IntentOutcome> {
  // A new command's review is this call's to answer, not an earlier call's.
  dropLateReviews(lateReviews.filter((late) => late.b === b));
  const askedAt = Date.now();
  const waitedMs = opts.appearMs ?? 3000;
  const dialog = await b.$(".intent-dialog");
  try {
    await dialog.waitForDisplayed({ timeout: waitedMs });
  } catch {
    if (opts.late !== false) await rememberLateReview(b, opts, waitedMs, askedAt);
    return "none";
  }
  if (opts.cancel) {
    await (await b.$(".intent-dialog .sec-btn-secondary")).click();
    await gone(b, ".intent-dialog");
    return "cancelled";
  }
  const ack = await b.$(".intent-dialog .sec-review-ack input[type=checkbox]");
  if ((await ack.isExisting()) && !(await ack.isSelected())) await ack.click();
  const field = await b.$(".intent-dialog .intent-dialog-field");
  if (await field.isExisting()) {
    const input = await field.$("input");
    if ((await input.getAttribute("type")) === "password") {
      await typeInto(input, opts.passphrase);
    } else {
      const label = await (await field.$("span")).getText();
      const subject = /^Type (.*) to confirm$/.exec(label.trim())?.[1] ?? "";
      await typeInto(input, subject);
    }
  }
  const commit = await b.$(".intent-dialog .sec-btn-commit, .intent-dialog .sec-btn-commit-danger");
  await commit.waitForEnabled({
    timeout: WAIT_MS,
    timeoutMsg: "intent commit button stayed disabled",
  });
  const here = await b.getWindowHandle();
  await commit.click();
  await committed(b, here);
  return "committed";
}

/**
 * Once a committed review's dialog has closed. A committed logout closes the
 * window the dialog is in; polling it then fails with "No window could be
 * found" (the hang in walk 2, after B1). A committed invite, friend request
 * or accept is held in the dialog, saying "Publishing your identity…", until
 * our records are (FC3); the dialog then closes, or names a failed publish.
 */
async function committed(b: Browser, here: string): Promise<void> {
  const windowClosed = async () => {
    const handles = await b.getWindowHandles().catch(() => null);
    return handles !== null && !handles.includes(here);
  };
  const deadline = Date.now() + NET_WAIT_MS;
  for (;;) {
    if (await windowClosed()) return;
    // The owner can close after the handle check, while WebKit is answering
    // the DOM query. Check the handles again if the query fails.
    try {
      if (!(await (await b.$(".intent-dialog")).isDisplayed())) return;
    } catch {
      if (await windowClosed()) return;
    }
    const note = await ownRecordsNote(b).catch(() => "");
    if (note.startsWith(PUBLISH_FAILED)) throw new Error(`intent dialog after commit: ${note}`);
    if (Date.now() >= deadline) {
      if (await windowClosed()) return;
      throw new Error(`intent dialog stayed open after commit${note ? ` saying "${note}"` : ""}`);
    }
    await sleep(250);
  }
}

/** `work`, or a rejection with `msg` after `ms` (the work itself is not cancelled). */
export function within<T>(work: Promise<T>, ms: number, msg: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const deadline = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(msg)), ms);
  });
  return Promise.race([work, deadline]).finally(() => clearTimeout(timer));
}

/** The identity bar's name field, focus, label and intent dialog, read in
 *  the page: B12 names them on a failure (it failed 3 of 7 walks). */
export function identityBarState(b: Browser): Promise<string> {
  return b.execute(() => {
    const f = document.querySelector<HTMLInputElement>(".identity-bar-edit");
    const label = document.querySelector(".identity-bar-name")?.textContent ?? "none";
    const focus = document.activeElement?.className || document.activeElement?.tagName || "none";
    return `field=${f ? JSON.stringify(f.value) : "gone"} focus=${focus} label=${JSON.stringify(label)} dialog=${!!document.querySelector(".intent-dialog")}`;
  });
}

/**
 * Where the window `b` is in stands in applying its skin (useSkin): what the
 * Host serves it (`get_skin`), the sheet it links, whether the applied sheet
 * is staged (`media="not all"`: every image decoded, waiting on native's
 * layout snapshot) or not (decoding, or never told), and its layout. For a
 * failure's text, so a stalled apply names its side.
 */
export async function skinPipeline(b: Browser, want?: string): Promise<string> {
  const { served, rejected, link, loaded, staged, layout } = await b.execute(async () => {
    const link = document.getElementById("rekindle-skin") as HTMLLinkElement | null;
    const staged = Array.from(
      document.querySelectorAll<HTMLLinkElement>('link[media="not all"]')
    ).map((l) => l.getAttribute("href") ?? "");
    const layout =
      document.querySelector(".app-frame[data-skin-frame]")?.getAttribute("data-skin-layout") ??
      "no skin frame";
    const w = window as unknown as {
      __TAURI_INTERNALS__: {
        invoke(cmd: string, args: unknown): Promise<{ value: { tokensHref: string } }>;
      };
    };
    const outcome = await w.__TAURI_INTERNALS__.invoke("get_skin", { id: null }).then(
      (r) => ({ served: r.value.tokensHref, rejected: null }),
      (e: unknown) => ({ served: null, rejected: e })
    );
    return {
      ...outcome,
      link: link?.getAttribute("href") ?? "none",
      loaded: !link || !!link.sheet,
      staged,
      layout,
    };
  });
  const answer = served ?? `get_skin failed: ${errorMessage(rejected)}`;
  const target = want || answer;
  const stage = staged.includes(target)
    ? "staged (waiting on native's layout)"
    : staged.length
      ? `not staged; other sheets staged ${JSON.stringify(staged)}`
      : "not staged (decoding, or never told)";
  return `the Host serves ${answer}; linked ${link}${loaded ? "" : " (not loaded)"}; ${target} ${stage}; layout ${layout}`;
}

/**
 * From now until the page reloads, record the window's `[tree-memory]`
 * console lines (each kept and restored skin-tree place, with its key) and
 * when they came (`performance.now()`), so a later failure can show every
 * mount and pack switch before it, not only those after its own watch.
 * Idempotent.
 */
export async function recordTreeMemory(b: Browser): Promise<void> {
  await b.execute(() => {
    const w = window as Window & { __treeMemoryLog?: { t: number; text: string }[] };
    if (w.__treeMemoryLog) return;
    const log: { t: number; text: string }[] = [];
    w.__treeMemoryLog = log;
    const info = console.info.bind(console);
    console.info = (...args: unknown[]) => {
      const text = args.map(String).join(" ");
      if (text.startsWith("[tree-memory]")) log.push({ t: performance.now(), text });
      info(...args);
    };
  });
}
