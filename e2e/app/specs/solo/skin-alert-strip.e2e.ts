// The skin alert on an open window (useSkin.ts showSkinError; plan SKC4c):
// a failed switch leaves the old skin and puts the Host's notice in a strip
// above the page, in flow, and the page scrolls beneath it instead of
// clipping (22-skin-frame.css). With the strip up, the last control of the
// buddy list (its bottom bar) and of a chat window (its Send) is still
// reachable: focused, it scrolls fully into view below the strip, and it is
// seen by the owner's rule: hiding it alone changes the pixels in its box
// (painted.ts), and showing it again brings the same pixels back. Both
// layouts (ADR 0024): the skin authored at the window's size, and the same
// skin reflowed once the window is squeezed below the pack's minimum.
//
// The strip is placed here by the test, with the class and role the shell
// gives it: what is checked is the layout under it, not how a switch fails
// (scripts/tests/skin-reapply.mjs covers that).

import { browser, expect } from "@wdio/globals";
import { switchTo } from "../../../walk/helpers.ts";
import { BUDDY } from "../../../walk/nav.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import { createIdentity, newUser, openChat, type User } from "../../journeys.ts";
import { painted } from "../../painted.ts";
import { decodePng } from "../../png.ts";
import { shot } from "../../shots.ts";
import { befriendFleet } from "../../social.ts";
import { nativeWayland, sizeWindow, skinLayoutShown, treeLimits } from "../../windows.ts";

interface Reach {
  /** The last control in the page, by tag and accessible name. */
  control: string;
  /** Its box once focused, and the strip's foot and the viewport's height. */
  top: number;
  bottom: number;
  stripBottom: number;
  viewport: number;
  /** Whether focus landed on it. */
  focused: boolean;
}

/** With a strip up in the window `browser` is in, focus its page's last control and measure it. */
async function lastControlUnderStrip(): Promise<Reach | string> {
  return (await browser.execute(() => {
    const strip = document.createElement("div");
    strip.className = "skin-load-error";
    strip.setAttribute("role", "alert");
    strip.textContent = "skin alert strip (placed by the test)";
    document.body.prepend(strip);
    const root = document.getElementById("root");
    if (!root) return "no #root";
    const controls = Array.from(
      root.querySelectorAll<HTMLElement>(
        'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
      )
    ).filter((el) => el.getClientRects().length > 0);
    const last = controls[controls.length - 1];
    if (!last) return "no control in the page";
    // Marked so the pixel check below can name it.
    last.setAttribute("data-strip-last", "");
    last.focus({ preventScroll: true });
    // Read the forced layout after an instant scroll. WebKit can suspend
    // animation frames for a resized window. The screenshot checks paint below.
    last.scrollIntoView({ block: "nearest", behavior: "instant" });
    const box = last.getBoundingClientRect();
    const name = last.getAttribute("aria-label") ?? last.getAttribute("title") ?? (last.textContent ?? "").trim().slice(0, 40);
    return {
      control: `${last.tagName.toLowerCase()} "${name}"`,
      top: box.top,
      bottom: box.bottom,
      stripBottom: strip.getBoundingClientRect().bottom,
      viewport: window.innerHeight,
      focused: document.activeElement === last,
    };
  })) as Reach | string;
}

const LAST = "[data-strip-last]";

/**
 * Whether the marked control is seen, by the owner's rule: hidden alone
 * (`visibility: hidden`), the pixels inside its box change, and shown again
 * they come back. Faults, else none.
 */
async function seenAndBack(where: string): Promise<string[]> {
  // Focus was checked already; blurred here so a focus ring or caret, which
  // hiding the control can drop, is not counted as a change on its return.
  await browser.execute(() => (document.activeElement as HTMLElement | null)?.blur());
  const before = decodePng(Buffer.from(await browser.takeScreenshot(), "base64"));
  const paint = await painted(browser, LAST);
  const after = decodePng(Buffer.from(await browser.takeScreenshot(), "base64"));
  const scale = before.width / ((await browser.execute(() => window.innerWidth)) as number);
  const [x0, y0, x1, y1] = [
    Math.max(0, Math.floor(paint.box[0] * scale)),
    Math.max(0, Math.floor(paint.box[1] * scale)),
    Math.min(before.width, Math.ceil(paint.box[2] * scale)),
    Math.min(before.height, Math.ceil(paint.box[3] * scale)),
  ];
  let back = 0;
  for (let y = y0; y < y1; y++) {
    for (let x = x0; x < x1; x++) {
      const i = (y * before.width + x) * 4;
      for (let k = 0; k < 4; k++) {
        if (before.data[i + k] !== after.data[i + k]) {
          back += 1;
          break;
        }
      }
    }
  }
  console.log(`[strip] ${where}: hidden, ${paint.changed} of ${paint.total} px changed; shown again, ${back} px differ from before`);
  const out: string[] = [];
  if (paint.total === 0 || paint.changed === 0) out.push(`${where}: hiding the last control changed no pixel in its box ${JSON.stringify(paint.box)}`);
  if (back !== 0) out.push(`${where}: shown again, ${back} of ${paint.total} px in its box differ from before`);
  return out;
}

/** Take the strip down again, and the mark. */
async function removeStrip(): Promise<void> {
  await browser.execute(() => {
    for (const strip of Array.from(document.querySelectorAll("body > .skin-load-error"))) strip.remove();
    for (const el of Array.from(document.querySelectorAll("[data-strip-last]"))) el.removeAttribute("data-strip-last");
  });
}

/** Focus and scroll faults (whether it is seen is `seenAndBack`'s pixels, not boxes). */
function reachable(where: string, got: Reach | string): string[] {
  if (typeof got === "string") return [`${where}: ${got}`];
  const out: string[] = [];
  if (!got.focused) out.push(`${where}: ${got.control} did not take focus`);
  if (got.top < got.stripBottom - 1) out.push(`${where}: ${got.control} starts at ${got.top}, under the strip (foot ${got.stripBottom})`);
  if (got.bottom > got.viewport + 1) out.push(`${where}: ${got.control} ends at ${got.bottom}, past the window (${got.viewport})`);
  return out;
}

/**
 * In the window `browser` is in: the strip's checks with the skin authored,
 * then reflowed below its minimum, the window's size restored after.
 */
async function bothLayouts(where: string, shotName: string): Promise<string[]> {
  const faults: string[] = [];
  await skinLayoutShown(browser, "authored", `${where} at its size`);
  const authored = await lastControlUnderStrip();
  console.log(`[strip] ${where} authored: ${JSON.stringify(authored)}`);
  await shot(`${shotName}-strip`);
  faults.push(...reachable(`${where} authored`, authored));
  if (typeof authored !== "string") faults.push(...(await seenAndBack(`${where} authored`)));
  await removeStrip();

  // A native Wayland client cannot resize itself (xdg-shell): no reflowed pass there.
  if (nativeWayland(browser)) {
    console.log(`[strip] ${where}: native Wayland, the window keeps its size; reflowed pass skipped`);
    return faults;
  }
  const size = await browser.getWindowSize();
  // The window's own floor (T38: the window holds it against any smaller
  // size): below the shown pack's served minimum where its reflow is usable
  // smaller, and native lays the skin reflowed there; else the pack's
  // minimum (`pack_floor`), where it lays authored, asserted so.
  const limits = await treeLimits(browser);
  if (!limits) throw new Error(`${where}: the window lays no skin tree`);
  if (limits.floor.width >= limits.min.width && limits.floor.height >= limits.min.height) {
    console.log(`[strip] ${where}: its floor is the pack's minimum; no reflowed layout to check`);
    return faults;
  }
  await sizeWindow(browser, limits.floor);
  try {
    await skinLayoutShown(browser, "reflowed", `${where} below its minimum`);
    const reflowed = await lastControlUnderStrip();
    console.log(`[strip] ${where} reflowed: ${JSON.stringify(reflowed)}`);
    await shot(`${shotName}-strip-reflowed`);
    faults.push(...reachable(`${where} reflowed`, reflowed));
    if (typeof reflowed !== "string") faults.push(...(await seenAndBack(`${where} reflowed`)));
    await removeStrip();
  } finally {
    await browser.setWindowSize(size.width, size.height);
  }
  return faults;
}

describe("the skin alert strip covers no control (SKC4c)", function () {
  this.timeout(900_000);
  const me: User = { ...newUser("strip"), displayName: "Ari" };
  let peers: Peer[] = [];

  after(async () => {
    await stopFleet(peers);
  });

  it("with the strip up, the buddy list's and a chat window's last controls scroll into view below it, authored and reflowed", async () => {
    await createIdentity(browser, me);
    peers = await startFleet(["Bea"]);
    await befriendFleet(browser, me, peers);
    const faults: string[] = [];

    await switchTo(browser, BUDDY);
    faults.push(...(await bothLayouts("buddy list", "buddy-list")));

    await openChat(browser, "Bea");
    faults.push(...(await bothLayouts("chat", "chat")));

    expect(faults).toEqual([]);
  });
});
