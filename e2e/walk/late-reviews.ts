import type { Browser } from "webdriverio";

export type IntentOutcome = "none" | "committed" | "cancelled";
export type IntentOptions = {
  passphrase: string;
  cancel?: boolean;
  appearMs?: number;
  late?: boolean;
};

/**
 * A review that had not shown when the initial wait ended.
 * The Host raises a review when the command reaches it, and that can take
 * longer than any fixed wait (a skin import's review showed 2.5 to 4.6 s
 * after the click on an idle machine, and later under load). The waits in
 * helpers.ts (`shown`, `byText`, `waitUntil`, `untilPublished`) answer it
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
  expiresAt: number;
  /** The running waits that claimed it. */
  claims: number;
  /** A wait is looking at it now: no other wait may answer it too. */
  busy: boolean;
}

const lateReviews: LateReview[] = [];

function dropLateReviews(mine: readonly LateReview[]): void {
  for (const late of mine) {
    const at = lateReviews.indexOf(late);
    if (at >= 0) lateReviews.splice(at, 1);
  }
}

/** A new command's review takes precedence over an earlier review of this browser. */
export function forgetBrowserReviews(b: Browser): void {
  dropLateReviews(lateReviews.filter((late) => late.b === b));
}

/** Forget every pending late review: a test starts with none (base.conf.ts `beforeTest`). */
export function forgetLateReviews(): void {
  lateReviews.length = 0;
}

/** The late reviews a wait starting now may answer: `b`'s, or all without a browser. */
export function claimLateReviews(b?: Browser): LateReview[] {
  const mine = lateReviews.filter((late) => b === undefined || late.b === b);
  for (const late of mine) late.claims += 1;
  return mine;
}

/** A wait ended: a review no running wait still claims is dropped. */
export function releaseLateReviews(mine: readonly LateReview[]): void {
  for (const late of mine) late.claims -= 1;
  dropLateReviews(mine.filter((late) => late.claims <= 0));
}

/** Leave a review that hasn't shown yet for the caller's next wait to answer. */
export async function rememberLateReview(
  b: Browser,
  opts: { passphrase: string; cancel?: boolean },
  waitedMs: number,
  askedAt: number,
  expiresAt: number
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
    expiresAt,
    claims: 0,
    busy: false,
  });
}

/** Whether a review is on show in `b`'s window; a window that can't be read shows none. */
async function reviewShown(b: Browser): Promise<boolean> {
  try {
    return await (await b.$(".intent-dialog")).isDisplayed();
  } catch {
    return false;
  }
}

/**
 * Answer any of `mine` that has now shown in the window its caller was in.
 * Answers how long the answering took, which the calling wait adds to its
 * deadline: the outcome it waits for could not come before the answer.
 */
export async function answerLateReviews(
  mine: readonly LateReview[],
  resolveIntent: (browser: Browser, opts: IntentOptions) => Promise<IntentOutcome>
): Promise<number> {
  if (mine.length === 0) return 0;
  let spent = 0;
  for (const late of mine) {
    // Taken before the first await, so two waits never answer one review.
    if (late.busy || !lateReviews.includes(late)) continue;
    late.busy = true;
    try {
      if (Date.now() > late.expiresAt) {
        dropLateReviews([late]);
        continue;
      }
      // Its window has closed: the review can never show. The driver keeps
      // naming a closed window as the current one, so the open windows are
      // what is asked, and nothing is looked up in a window that is gone.
      const open = await late.b.getWindowHandles().catch(() => null);
      if (open !== null && !open.includes(late.handle)) {
        dropLateReviews([late]);
        continue;
      }
      const here = await late.b.getWindowHandle().catch(() => "");
      if (here !== late.handle) continue;
      if (!(await reviewShown(late.b))) continue;
      dropLateReviews([late]);
      const started = Date.now();
      // Answering is for the caller's sake: if it fails, the wait goes on
      // and reports its own condition, with this line beside it.
      const outcome = await resolveIntent(late.b, {
        passphrase: late.passphrase,
        cancel: late.cancel,
        appearMs: 0,
        late: false,
      }).catch(
        (e: unknown) => `failed (${e instanceof Error ? e.message.split("\n")[0] : String(e)})`
      );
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
