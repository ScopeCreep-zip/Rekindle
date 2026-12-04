// Plan E7.14: submitting a dialog's form and resolving its U1 review
// (ADR 0019), split from journeys.ts by topic.

import type { Browser } from "webdriverio";
import { gone, NET_WAIT_MS, present, resolveIntent, waitUntil } from "../walk/helpers.ts";
import type { User } from "./user.ts";

/**
 * After a submit: the U1 review (ADR 0019) appears, then is committed, or
 * the form closes with none. The review can take seconds to appear on a
 * busy node (layout run 3: the 7th community's review came after the 3 s
 * the walk allowed and stayed uncommitted), so this waits for whichever
 * comes first, up to the network bound.
 */
async function reviewThenGone(b: Browser, user: User, input: string): Promise<void> {
  let review = false;
  await waitUntil(
    async () => {
      review = await (await b.$(".intent-dialog")).isDisplayed().catch(() => false);
      return review || !(await present(b, input));
    },
    NET_WAIT_MS,
    `neither a review nor the form closing after submit (${input})`
  );
  if (review) await resolveIntent(b, { passphrase: user.passphrase });
  await gone(b, input, NET_WAIT_MS);
}

/**
 * The submit of the dialog form holding `input`. Another dialog can be open
 * over or under this one (the intent review is a `.modal-container` with
 * its own submit), and webdriverio's `$` refuses a selector matching two
 * (Linux, ddfc1e70b: StrictSelectorError in New Group).
 */
export async function formSubmit(
  b: Browser,
  input: string
): Promise<Awaited<ReturnType<Browser["$"]>>> {
  let submit: Awaited<ReturnType<Browser["$"]>> | undefined;
  await waitUntil(
    async () => {
      for (const candidate of await b.$$('.modal-container button[type="submit"]')) {
        const owns = await b.execute(
          (btn: HTMLButtonElement, sel: string) => Boolean(btn.form?.querySelector(sel)),
          candidate as unknown as HTMLButtonElement,
          input
        );
        if (owns) submit = candidate;
      }
      return submit !== undefined;
    },
    NET_WAIT_MS,
    `no dialog submit whose form holds ${input}`
  );
  if (!submit) throw new Error(`no dialog submit whose form holds ${input}`);
  return submit;
}

/** Submit the open modal's form (Create waits for "Connected", CreateCommunityModal.tsx) and resolve its review. */
export async function submitModal(b: Browser, user: User, input: string): Promise<void> {
  const submit = await formSubmit(b, input);
  await submit.waitForEnabled({
    timeout: NET_WAIT_MS,
    timeoutMsg: "the form's submit stayed disabled",
  });
  await submit.click();
  await reviewThenGone(b, user, input);
}
