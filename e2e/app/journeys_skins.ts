// Plan E7.14: the skin journeys the real-app specs share (applying,
// importing and keeping a skin, the login skin) and moving about a skin's
// tree (its views, the controls that show them); split from journeys.ts,
// which re-exports them.

import type { Browser } from "webdriverio";
import {
  byText,
  gone,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  skinPipeline,
  sleep,
  switchTo,
  waitUntil,
  xpathString,
} from "../walk/helpers.ts";
import { BUDDY, openPackPopup, pickNextFile, SETTINGS } from "../walk/nav.ts";
import type { User } from "./user.ts";

/**
 * `user` chooses built-in skin `name` in Settings → Appearance (its radio,
 * then the intent review), and the Settings window has linked its sheet;
 * the sheet's address. Coming back to Appearance from another tab mounts
 * it afresh, so its list is awaited first; the skin already in use is not
 * clicked, so its sheet is awaited all the same.
 */
export async function applySkin(b: Browser, user: User, name: string): Promise<string> {
  await switchTo(b, SETTINGS);
  // Settings on Appearance, again whenever it is not: the menu's Profile
  // (how Settings was opened) can land after our tab click and show Profile,
  // which hid the skin list mid-choice (Alloy, Simple X "never in use").
  const onAppearance = async (): Promise<void> => {
    if (!(await (await b.$(".skin-row-shown .skin-name")).isDisplayed().catch(() => false))) {
      await (await byText(b, ".form-tab", "Appearance")).click();
    }
  };
  // Appearance again on every read until its list shows the row in use:
  // the menu's Profile can land after the first tab click.
  await waitUntil(
    async () => {
      await onAppearance();
      return (await b.$(".skin-row-shown .skin-name")).isDisplayed().catch(() => false);
    },
    NET_WAIT_MS,
    "Settings never showed Appearance's skin in use"
  );
  const inUse = async (): Promise<string> => {
    await onAppearance();
    return (await (await b.$(".skin-row-shown .skin-name")).getText().catch(() => "")).trim();
  };
  const linked = async (): Promise<string> => (await b.execute(LINKED_SHEET)) as string;
  // The sheet shown before the change: the new one links only after every
  // image it lists has decoded (useSkin.ts), seconds after the row says
  // "in use", so any skin:// sheet before then is the old skin's.
  let before = "";
  if ((await inUse()) !== name) {
    // A window just opened links its current sheet only once its images
    // decode, so wait for it: read early, `before` was "" and the old skin's
    // sheet, linking late, passed as the new one (skin-login on c5802aa26,
    // both tests one skin behind after a fresh Settings window).
    await waitUntil(
      async () => {
        before = await linked();
        return before.startsWith("skin://");
      },
      NET_WAIT_MS,
      "Settings never linked its current skin's sheet"
    );
    // One fresh query per attempt for the row naming `name`: the list
    // re-renders (its library refreshes after an apply), and a row held
    // across that went stale ("element wasn't found" on Simple X).
    const radio = `//*[contains(concat(" ", normalize-space(@class), " "), " skin-row ")][.//*[contains(concat(" ", normalize-space(@class), " "), " skin-name ") and normalize-space(.)=${xpathString(name)}]]//input[@type="radio"]`;
    let lastError = "";
    await waitUntil(
      async () => {
        try {
          await onAppearance();
          const el = await b.$(radio);
          if (!(await el.isExisting())) {
            lastError = `Settings lists no skin named ${name}`;
            return false;
          }
          await el.click();
          return true;
        } catch (e) {
          lastError = e instanceof Error ? (e.message.split("\n")[0] ?? "") : String(e);
          return false;
        }
      },
      NET_WAIT_MS,
      ""
    ).catch(() => {
      throw new Error(`could not choose ${name} in Settings: ${lastError}`);
    });
    // The pick's review is answered whenever it appears, until the row
    // says the skin is in use: a review later than a fixed window went
    // unanswered and dropped the pick (autoAwayOff, the same race).
    await waitUntil(
      async () => {
        if (await (await b.$(".intent-dialog")).isDisplayed().catch(() => false)) {
          await resolveIntent(b, { passphrase: user.passphrase, appearMs: 1_000 });
          return false;
        }
        return (await inUse()) === name;
      },
      NET_WAIT_MS,
      `${name} never shown as the skin in use`
    );
  }
  let href = "";
  await waitUntil(
    async () => {
      href = await linked();
      return href.startsWith("skin://") && href !== before;
    },
    NET_WAIT_MS,
    ""
  ).catch(async () => {
    // Which side stopped, against the sheet linked before the pick.
    throw new Error(
      `Settings never linked ${name}'s sheet (before the pick ${before || "none"}): ${await skinPipeline(b)}`
    );
  });
  // Every window applies a new skin itself, after decoding its own art, and
  // a journey's next step acts in the buddy list: it shows the applied skin
  // before this returns. The Host's per-window served skin (get_skin, what
  // servedSkinShown compares) names the skin a window shows now, so it
  // cannot stand for the one just chosen: Alloy's community step pressed
  // Symbiosis's tree, Alloy's mounting 0.6-0.8 s later (disabled-reasons).
  await switchTo(b, BUDDY);
  await skinShown(b, href);
  await switchTo(b, SETTINGS);
  return href;
}

/**
 * Import the package `bytes` (a derived pack, skin-pack.ts `derivedPack`)
 * through Settings → Appearance → Import skin, choose it (its trial) and keep
 * it; the href of its sheet, as `applySkin` answers it.
 */
export async function importAndKeepSkin(
  b: Browser,
  user: User,
  bytes: Buffer,
  name: string
): Promise<string> {
  await switchTo(b, SETTINGS);
  await (await byText(b, ".form-tab", "Appearance")).click();
  await pickNextFile(b, `${name}.rkskin`, "application/octet-stream", bytes.toString("base64"));
  await (await byText(b, "button.form-btn-secondary", "Import skin")).click();
  const clicked = Date.now();
  const listed = async (): Promise<boolean> =>
    (await b.execute(
      (n: string) =>
        Array.from(document.querySelectorAll(".skin-row .skin-name")).some(
          (e) => e.textContent?.trim() === n
        ),
      name
    )) as boolean;
  // The Host raises the import's review when it has read the pack, which
  // has taken longer than any fixed wait (the review came after a single
  // 3 s wait and the import was then never committed): it is answered
  // whenever it shows, until the pack is listed.
  await waitUntil(
    async () => {
      const error = await b.$(".skin-error");
      if ((await error.isExisting()) && (await error.isDisplayed()))
        throw new Error(`the import was refused: ${await error.getText()}`);
      if (await listed()) return true;
      const review = await b.$(".intent-dialog");
      if ((await review.isExisting()) && (await review.isDisplayed())) {
        console.log(`[skin import] ${name}: review shown ${Date.now() - clicked} ms after Import`);
        await resolveIntent(b, { passphrase: user.passphrase, appearMs: 1000 });
      }
      return false;
    },
    NET_WAIT_MS,
    `${name} was never listed`
  );
  const href = await applySkin(b, user, name);
  // A library skin is on trial until kept (SkinTrialPrompt).
  await press(b, await shown(b, ".skin-trial .sec-btn-commit", NET_WAIT_MS));
  await resolveIntent(b, { passphrase: user.passphrase, appearMs: 1500 });
  await gone(b, ".skin-trial", NET_WAIT_MS);
  return href;
}

/** The href of the window's linked, loaded skin sheet (useSkin.ts LINK_ID), or "". */
export const LINKED_SHEET =
  'var l = document.getElementById("rekindle-skin"); return l && l.sheet ? l.getAttribute("href") : "";';

// On a framed first show or reload, the linked sheet can precede the
// rendered skin tree: the window stays hidden behind `data-skin-opening`
// (useSkin.ts) until applySkin commits, so a press or shot finds nothing.
const PRESENTED_SHEET = `return { opening: document.documentElement.hasAttribute("data-skin-opening"), href: (function () { ${LINKED_SHEET} })() };`;

/**
 * Wait until the window `b` is in shows the skin sheet `href` (applySkin's
 * answer). Each window links a new skin itself, after decoding its own
 * trees' art (plan SK4), and swaps its tree with that link (useSkin
 * setSkinShells), so until then it still draws the previous skin's tree.
 */
export async function skinShown(b: Browser, href: string): Promise<void> {
  let now = { opening: false, href: "" };
  await waitUntil(
    async () => {
      now = (await b.execute(PRESENTED_SHEET)) as typeof now;
      return !now.opening && now.href === href;
    },
    NET_WAIT_MS,
    ""
  ).catch(async () => {
    // Where this window's apply stopped, and what the Host serves it now.
    const pipeline = await skinPipeline(b, href);
    throw new Error(
      now.opening
        ? `the window never showed the applied skin: still hidden behind data-skin-opening (sheet ${now.href || "none"}); ${pipeline}`
        : `the window never showed the applied skin (shows ${now.href || "no sheet"}); ${pipeline}`
    );
  });
}

/**
 * Wait until the window `b` is in shows the skin the Host serves it now
 * (`get_skin`, the same call useSkin makes): a readiness check, not a skin
 * choice. A window draws its own layout until its skin's art decodes and its
 * sheet links, so a step or shot before then proves the plain layout. Fails
 * "the window never showed the applied skin" when the skin really is
 * missing (plan E7.14 (b), lead 2026-11-27).
 */
export async function servedSkinShown(b: Browser): Promise<void> {
  const href = (await b.execute(async () => {
    const w = window as unknown as {
      __TAURI_INTERNALS__: {
        invoke(cmd: string, args: unknown): Promise<{ value: { tokensHref: string } }>;
      };
    };
    return (await w.__TAURI_INTERNALS__.invoke("get_skin", { id: null })).value.tokensHref;
  })) as string;
  await skinShown(b, href);
}

/** In the open Settings → Appearance, `user` makes built-in skin `name` the login skin (its "Use as login skin", then the review), and its row says so. */
export async function setLoginSkin(b: Browser, user: User, name: string): Promise<void> {
  for (const row of await b.$$(".skin-row")) {
    if ((await (await row.$(".skin-name")).getText()).trim() !== name) continue;
    if (!(await (await row.$(".skin-badge")).isExisting())) {
      await press(b, await row.$(".skin-action"));
      await resolveIntent(b, { passphrase: user.passphrase, appearMs: 1500 });
    }
    await waitUntil(
      async () => await (await row.$(".skin-badge")).isExisting(),
      NET_WAIT_MS,
      `${name} never marked as the login skin`
    );
    return;
  }
  throw new Error(`Settings lists no skin named ${name}`);
}

/** Whether the skin tree's `view` node is shown (not under a hidden page, with a box). */
export async function skinViewShown(b: Browser, view: string): Promise<boolean> {
  return (await b.execute((v: string) => {
    const n = document.querySelector<HTMLElement>(`[data-skin-role="view:${v}"]`);
    return !!n && n.closest("[hidden]") === null && n.getBoundingClientRect().height > 0;
  }, view)) as boolean;
}

/** The first visible skin node matching `selector` in `b`'s window, or "". */
async function visibleSkinNode(b: Browser, selector: string): Promise<string> {
  return (await b.execute(
    (sel: string) =>
      Array.from(document.querySelectorAll<HTMLElement>(sel)).find(
        (n) => n.getBoundingClientRect().width > 0
      )?.dataset.skinNode ?? "",
    selector
  )) as string;
}

/**
 * The node a press on control `id` lands on: the control when it listens
 * for presses, else its first shown descendant that does (Xfire Classic's
 * tab is a text node over its button Part, which carries the press). A user
 * presses what they see; this presses what listens there.
 */
async function pressNode(b: Browser, id: string): Promise<string> {
  return (await b.execute((control: string) => {
    const pressable = (n: Element): boolean =>
      /\b(leftDown|click)\b/.test(n.getAttribute("data-skin-on") ?? "");
    const root = document.querySelector(`[data-skin-node="${control}"]`);
    if (!root || pressable(root)) return control;
    const inner = Array.from(root.querySelectorAll<HTMLElement>("[data-skin-on]")).find(
      (n) => pressable(n) && n.getBoundingClientRect().width > 0
    );
    return inner?.dataset.skinNode ?? control;
  }, id)) as string;
}

/**
 * Press the main window's control for `view` as the pack offers it: its tab
 * or knob, the knob cycled until the view shows, or the item in the pack's
 * popup rail. What the press opens is the caller's to wait for (a view, or a
 * panel such as the notifications inbox, which Symbiosis's tab toggles).
 */
export async function pressSkinControl(b: Browser, view: string): Promise<void> {
  await switchTo(b, BUDDY);
  // The window draws its own layout until its skin links (after a reload,
  // too): wait for the served skin before looking for its controls (plan
  // E7.14 (b)); a skin that never shows fails as such, not as "no control".
  await servedSkinShown(b);
  const control = await visibleSkinNode(
    b,
    `[data-skin-role="tab:${view}"], [data-skin-role="knob:${view}"]`
  );
  if (control) {
    await press(b, await b.$(`[data-skin-node="${await pressNode(b, control)}"]`));
  } else if (await visibleSkinNode(b, '[data-skin-role^="knob:"]')) {
    for (let i = 0; i < 4 && !(await skinViewShown(b, view)); i++) {
      await press(
        b,
        await b.$(`[data-skin-node="${await visibleSkinNode(b, '[data-skin-role^="knob:"]')}"]`)
      );
      await sleep(600);
    }
  } else {
    // A choice in the rail leaves the popup open: openPackPopup uses the
    // open one, else presses the launcher.
    if (!(await openPackPopup(b)))
      throw new Error(`no control for ${view} in the main window, a knob or a popup`);
    // The rail's control, by the node that listens for its press (as in the
    // main window: a control may carry its press on a child Part).
    const item = await shown(b, `[data-skin-role="tab:${view}"], [data-skin-role="knob:${view}"]`);
    const id = (await item.getAttribute("data-skin-node")) ?? "";
    await press(b, await b.$(`[data-skin-node="${await pressNode(b, id)}"]`));
    await switchTo(b, BUDDY);
  }
}

/**
 * Under a skin's tree, press the pack's control for `view` wherever the Host
 * placed it (plan SK2-N4) and wait for the view: a tab or knob node; a knob
 * whose stops share one box (Combat), pressed round to the view; or a control
 * in a pack popup (StealthX's MainMenuPopup rail), pressed in the popup.
 */
export async function showSkinView(b: Browser, view: string): Promise<void> {
  await pressSkinControl(b, view);
  await waitUntil(() => skinViewShown(b, view), 10_000, `the ${view} view did not show`);
}
