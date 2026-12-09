import { getCurrentWindow } from "@tauri-apps/api/window";
import { batch, createSignal, onCleanup } from "solid-js";
import { subscribeSkinApplyFailed, subscribeSkinEvents } from "../ipc/channels";
import { commands } from "../ipc/commands";
import type { BrandGlyphName, SkinApplied, SkinApplyFailure } from "../ipc/commands/dto";
import type { CallControl, SkinLayoutSnapshot, SkinShell } from "../ipc/commands/dto_skin_tree";
import { Channel } from "../ipc/invoke";
import { errorMessage } from "../utils/error";
import {
  commitLayout,
  committedLayout,
  followSkinLayout,
  skinLayoutMode,
  snapshotFor,
} from "./skin_layout";

/// The shown skin's window outlines (plan SK2-S2): set with the sheet that
/// places their nodes, so the nested divs and their rules always belong to
/// the same skin.
const [skinShells, setSkinShells] = createSignal<SkinShell[]>([]);
/// The mark the shown skin's title strip draws (plan BR), set with its sheet.
const [skinTitleLogo, setSkinTitleLogo] = createSignal<BrandGlyphName | undefined>();

/** The Rekindle mark the shown skin's title strip draws, if its strip has a logo. */
export function titleLogo(): BrandGlyphName | undefined {
  return skinTitleLogo();
}

/// The shown skin's id, set with its trees: a tree's kept place (its view,
/// pages, focus, scroll; tree_memory.ts) is the shown skin's, never carried
/// to another pack, whose control groups and pages differ.
const [shownSkinId, setShownSkinId] = createSignal("");

/** The id of the skin this window shows (empty before its first apply). */
export function shownSkin(): string {
  return shownSkinId();
}

/// How many sheets this window has linked: what reads the shown skin's
/// custom properties (a pack-served icon, plan SK17-7a) reads them again.
const [sheetsLinked, setSheetsLinked] = createSignal(0);

/** Bumps each time this window links a skin's sheet (its custom properties may have changed). */
export function skinSheetLinked(): number {
  return sheetsLinked();
}

/**
 * Set the shown skin's trees, keeping each one whose content is unchanged
 * as the same object: a skin re-applied unchanged (every window's
 * `SkinApplied`) then never re-creates a window's tree, whose slot mounts
 * would re-append in a new order (plan CR1 audit).
 */
function setShells(next: SkinShell[]): void {
  setSkinShells((shown) =>
    next.map((n) => {
      const same = shown.find((s) => s.window === n.window && s.popup?.name === n.popup?.name);
      return same && JSON.stringify(same) === JSON.stringify(n) ? same : n;
    })
  );
}

/** The shown skin's outline for `window`, if it lays that window as a tree. */
export function skinShell(window: SkinShell["window"]): SkinShell | undefined {
  return skinShells().find((s) => s.window === window && s.popup === undefined);
}

/** The Host matched this call action to an authored chat control. */
export function skinAuthorsCall(control: CallControl): boolean {
  return skinShell("chat")?.callControls?.includes(control) === true;
}

const groupCallActions = {
  start: "groupStart",
  join: "groupJoin",
  end: "groupEnd",
} as const;

export function skinAuthorsGroupCall(control: keyof typeof groupCallActions | "cancel"): boolean {
  return (
    skinAuthorsCall(control) || (control !== "cancel" && skinAuthorsCall(groupCallActions[control]))
  );
}

/** The shown skin's tree for its popup `name` (plan SK2-P1b), if it lays one. */
export function skinPopupShell(name: string): SkinShell | undefined {
  return skinShells().find((s) => s.popup?.name === name);
}

/** The popup this window shows: `/popup/<name>`. */
export function popupName(): string {
  return decodeURIComponent(window.location.pathname.replace(/^\/popup\//, ""));
}

/**
 * The trees of `shells` this window lays (plan SK4): a popup window its
 * popup's, the buddy list, chat and community windows their window's own;
 * every other window none, so it decodes none of their art.
 */
function boundShells(shells: SkinShell[]): SkinShell[] {
  const path = window.location.pathname;
  if (path.startsWith("/popup/")) {
    const name = popupName();
    return shells.filter((s) => s.popup?.name === name);
  }
  // A community window with a community (`/community?id=`, plan SKW1) wears
  // the community frame; the community browser (no `id`) none.
  const kind = framedWindow();
  return kind ? shells.filter((s) => s.window === kind && s.popup === undefined) : [];
}

/// The one `<link>` each window swaps (plan E7.7.2 "Apply").
const LINK_ID = "rekindle-skin";

/**
 * Plan E7.7.2 "Apply": this window shows the skin the Host resolves (the
 * identity's choice, or before unlock the device login skin). It sets
 * `:root[data-skin-base]` from the active variant and points one
 * `<link rel="stylesheet">` at the skin's `@layer skin` stylesheet on the
 * `skin://` scheme; on every `SkinChanged` it does both again. Nothing
 * goes through `style.setProperty`: element styles would beat every
 * layer, high contrast included. Mounted once per webview, in `main.tsx`.
 */
export function useSkin(): void {
  let stopped = false;
  let received = false;
  const frame = framedWindow();
  if (frame) {
    // Hidden until this document's first committed skin (applySkin clears it
    // before the commit that lets native reveal the window); a deadline
    // failure shows the error instead.
    document.documentElement.dataset.skinOpening = "";
    void commands
      .waitSkinOpen()
      .then((error) => {
        if (error !== null && !stopped) showOpeningError(error);
      })
      .catch(logSkinError);
  }
  // ADR 0024: a framed window follows the layout native serves for its
  // actual allocation (authored, or the same skin reflowed).
  const stopLayout = frame ? followSkinLayout() : undefined;
  const apply = (skin: SkinApplied): void => {
    if (!openingFailed) void applySkin(skin, frame).catch(logSkinError);
  };
  const unsubscribe = subscribeSkinEvents((skin) => {
    received = true;
    apply(skin);
  });
  const unsubscribeFailure = subscribeSkinApplyFailed(({ window, cause, notice, reverted }) => {
    // The Host's words for it (SkinApplyFailure::notice), never the shell's.
    if (cause.type === "loadTimeout" && window === getCurrentWindow().label && !reverted) {
      // Native also reports a switch whose allocation or JS handler never started.
      showSkinError(notice);
    }
  });
  void commands
    .getSkin()
    .then((skin) => {
      if (!stopped && !received) apply(skin);
    })
    .catch((error: unknown) => {
      if (!stopped && !received) showSkinError(errorMessage(error));
      logSkinError(error);
    });
  onCleanup(() => {
    stopped = true;
    stopLayout?.();
    pending?.abort();
    void unsubscribe.then((unlisten) => unlisten());
    void unsubscribeFailure.then((unlisten) => unlisten());
  });
}

function showOpeningError(message: string): void {
  openingFailed = true;
  pending?.abort();
  document.documentElement.dataset.skinOpening = "";
  if (!skinError) showSkinError(message);
}

/**
 * Show `message` (the Host's words) in this window's skin alert: the whole
 * window while it opens, else a strip above the page, in flow, so the page
 * shrinks beneath it and no control is covered (22-skin-frame.css).
 */
function showSkinError(message: string): void {
  if (!skinError) {
    skinError = document.createElement("div");
    skinError.className = "skin-load-error";
    skinError.setAttribute("role", "alert");
    document.body.prepend(skinError);
  }
  skinError.textContent = message;
}

function logSkinError(error: unknown): void {
  console.error("Skin presentation failed", errorMessage(error));
}

let generation = 0;
let pending: AbortController | undefined;
let openingFailed = false;
let skinError: HTMLDivElement | undefined;

function framedWindow(): SkinShell["window"] | undefined {
  const path = window.location.pathname;
  if (path === "/buddy-list") return "main";
  if (path.startsWith("/chat")) return "chat";
  if (path.startsWith("/community") && new URLSearchParams(window.location.search).has("id")) {
    return "community";
  }
  return undefined;
}

/**
 * Hold decoded images through the stylesheet swap. A native deadline
 * cancels the apply even if neither the image decoder nor the link settles.
 */
async function applySkin(skin: SkinApplied, frame: SkinShell["window"] | undefined) {
  pending?.abort();
  const attempt = new AbortController();
  pending = attempt;
  const serial = ++generation;
  const shown = document.getElementById(LINK_ID);

  const expired = new Channel<string>((message) => {
    if (!attempt.signal.aborted) {
      attempt.abort();
      showSkinError(message);
    }
  });
  let attemptId: string | null = null;
  let href: string | null = null;
  let snapshot: SkinLayoutSnapshot | null = null;
  try {
    attemptId = await commands.startSkinApply(serial, skin.id, skin.tokensHref, expired);
    if (attemptId === null || attempt.signal.aborted) return;
    snapshot = await untilAborted(commitSkin(skin, shown, frame, attempt.signal), attempt.signal);
    if (!attempt.signal.aborted) {
      href = skin.tokensHref;
      skinError?.remove();
      skinError = undefined;
      // Displayable before the commit below, which is what lets native
      // reveal the window: its first shown frame is the skinned page.
      if (frame && !openingFailed) delete document.documentElement.dataset.skinOpening;
    }
  } catch (error) {
    if (attempt.signal.aborted) return;
    logSkinError(error);
    const notice = await report(
      skin,
      error instanceof SkinImageError
        ? { type: "imageDecode", data: { path: error.path } }
        : {
            type: "sheetError",
            data: { detail: error instanceof Error ? error.message : String(error) },
          }
    );
    if (
      notice !== null &&
      !attempt.signal.aborted &&
      document.documentElement.dataset.skinOpening === undefined
    ) {
      showSkinError(notice);
    }
  } finally {
    attempt.abort();
    if (attemptId !== null) await commands.finishSkinApply(attemptId, href);
  }
  // After the DOM commit: native may tighten the window's input region.
  if (href !== null) committedLayout(snapshot);
}

/**
 * Decode this window's art and load the sheet inactive, then commit the
 * sheet, shell, title and layout mode in one update against the newest
 * snapshot for this skin content (a framed window, ADR 0024). Answers the
 * snapshot committed, or null where the window has none.
 */
async function commitSkin(
  skin: SkinApplied,
  shown: HTMLElement | null,
  frame: SkinShell["window"] | undefined,
  signal: AbortSignal
): Promise<SkinLayoutSnapshot | null> {
  const sameSheet = shown?.getAttribute("href") === skin.tokensHref;
  let next: HTMLLinkElement | null = null;
  // Held until the commit, so the decoded images stay in this document's cache.
  let images: HTMLImageElement[] = [];
  if (!sameSheet) {
    const path = window.location.pathname;
    const frameArt = path === "/settings" || path === "/profile" ? "community" : frame;
    const hrefs = [
      ...new Set([
        ...skin.images,
        ...(frameArt ? (skin.frameImages?.[frameArt] ?? []) : []),
        ...boundShells(skin.shells ?? []).flatMap((s) => s.images),
      ]),
    ];
    images = hrefs.map((href) => {
      const img = new Image();
      img.src = href;
      return img;
    });
    signal.addEventListener(
      "abort",
      () => {
        for (const img of images) img.removeAttribute("src");
      },
      { once: true }
    );
    await Promise.all(
      images.map((img, i) =>
        img.decode().catch(() => {
          throw new SkinImageError(hrefs[i]);
        })
      )
    );
    if (signal.aborted) return null;
    next = await linkSheet(skin.tokensHref, signal);
  }
  const snapshot = frame ? await snapshotFor(skin.tokensHref, signal) : null;
  if (signal.aborted) {
    next?.remove();
    return null;
  }
  const staged = next;
  batch(() => {
    if (staged) {
      shown?.remove();
      staged.id = LINK_ID;
      staged.removeAttribute("media");
    }
    document.documentElement.dataset.skinBase = skin.base;
    setShownSkinId(skin.id);
    setShells(skin.shells ?? []);
    setSkinTitleLogo(skin.titleLogo);
    if (staged) setSheetsLinked((n) => n + 1);
    commitLayout(skin.tokensHref, snapshot);
  });
  images.length = 0;
  if (frame) {
    const shell = skin.shells?.find((s) => s.window === frame && !s.popup);
    await waitForTree(frame, shell, signal);
  }
  return snapshot;
}

function untilAborted<T>(work: Promise<T>, signal: AbortSignal): Promise<T | null> {
  return Promise.race([
    work,
    new Promise<null>((resolve) =>
      signal.addEventListener("abort", () => resolve(null), { once: true })
    ),
  ]);
}

/**
 * The route is lazy; wait until its frame and the served tree, as the
 * committed mode lays it (authored `.skin-tree`, reflowed `.skin-reflow`),
 * are in the DOM.
 */
function waitForTree(
  frame: SkinShell["window"],
  shell: SkinShell | undefined,
  signal: AbortSignal
): Promise<void> {
  const hasTree = () => {
    const tree =
      shell === undefined
        ? ""
        : skinLayoutMode() === "reflowed" && shell.reflow
          ? " .skin-reflow"
          : " .skin-tree";
    return document.querySelector(`.app-frame[data-skin-frame="${frame}"]${tree}`) !== null;
  };
  // Native can deliver a revised layout while the lazy window mounts.
  if (signal.aborted || hasTree()) return Promise.resolve();
  return new Promise((resolve) => {
    const observer = new MutationObserver(() => {
      if (hasTree()) stop();
    });
    const stop = () => {
      observer.disconnect();
      signal.removeEventListener("abort", stop);
      resolve();
    };
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributeFilter: ["class", "data-skin-frame"],
    });
    signal.addEventListener("abort", stop, { once: true });
  });
}

class SkinImageError extends Error {
  constructor(readonly path: string) {
    super(`${path} failed to decode`);
  }
}

/**
 * Load `href` as an inactive sheet (`media="not all"`): it applies only
 * when the commit removes that, together with the shell and layout.
 */
function linkSheet(href: string, signal: AbortSignal): Promise<HTMLLinkElement> {
  return new Promise((resolve, reject) => {
    const next = document.createElement("link");
    next.rel = "stylesheet";
    next.media = "not all";
    next.href = href;
    const cancel = (): void => {
      next.remove();
    };
    signal.addEventListener("abort", cancel, { once: true });
    next.addEventListener(
      "load",
      () => {
        signal.removeEventListener("abort", cancel);
        resolve(next);
      },
      { once: true, signal }
    );
    next.addEventListener(
      "error",
      () => {
        cancel();
        reject(new Error(`${href} failed to load`));
      },
      { once: true, signal }
    );
    document.head.appendChild(next);
  });
}

/**
 * Tell the Host this window could not apply `skin` (plan SK2-T1). The
 * window only reports: the Host logs it, tells this window and Settings,
 * and reverts `skin` if it is on trial. It answers what the window tells
 * the user, in its words (SkinApplyFailure::notice); null if the report
 * did not reach it.
 */
async function report(skin: SkinApplied, cause: SkinApplyFailure): Promise<string | null> {
  try {
    return await commands.reportSkinApplyFailed(skin.id, cause);
  } catch (err: unknown) {
    console.error(`skin ${skin.id}: the failure was not reported`, err);
    return null;
  }
}
