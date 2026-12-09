import { type Browser, Key } from "webdriverio";
import { waitUntil } from "../walk/helpers.ts";
import { type FocusReading, focusIndicators, geometryLib } from "./geometry-page.ts";
import { shotOf } from "./shots.ts";

type FocusAudit =
  | ({ status: "measured" } & FocusReading)
  | { status: "not measurable here"; reason: string };

export interface FocusOptions {
  nativeWayland?: boolean;
  menuShot?: string;
}

/** Use the driver's native keyboard path. Linux presents the selected
 * toplevel and waits for GTK keyboard focus. On Mac the launcher gives the
 * app the front, and the page must confirm it holds keyboard focus. */
export async function auditFocus(
  b: Browser,
  rootSelector: string,
  skip: string[],
  options: FocusOptions = {}
): Promise<FocusAudit> {
  await b.execute(() => {
    const documentState = document as Document & { geometryTab?: AbortController };
    const tab = new AbortController();
    documentState.geometryTab = tab;
    document.documentElement.removeAttribute("data-geometry-tab");
    document.addEventListener(
      "keydown",
      (event) => {
        if (event.key === "Tab" && event.isTrusted && document.hasFocus()) {
          document.documentElement.setAttribute("data-geometry-tab", "");
        }
      },
      { capture: true, signal: tab.signal }
    );
    // Focusing an inactive tab for the audit must keep the current panel.
    const keepTab = (event: Event): void => {
      if (
        event.target instanceof Element &&
        event.target.matches('[role="tab"][aria-selected="false"]')
      ) {
        event.stopPropagation();
      }
    };
    document.addEventListener("focus", keepTab, { capture: true, signal: tab.signal });
    document.addEventListener("focusin", keepTab, { capture: true, signal: tab.signal });
  });
  try {
    try {
      await b.keys(Key.Tab);
    } catch (error) {
      if (
        options.nativeWayland &&
        String(error).includes(
          "The selected GTK window did not take keyboard focus when presented"
        ) &&
        !(await b.execute(() => document.hasFocus()))
      ) {
        const reason = "native Wayland refused keyboard focus; audited on X11 by wdio.conf.ts";
        console.log(`[focus] not measurable here (${reason})`);
        return { status: "not measurable here", reason };
      }
      throw error;
    }
    await waitUntil(
      () =>
        b.execute(
          () => document.hasFocus() && document.documentElement.hasAttribute("data-geometry-tab")
        ),
      10_000,
      "No trusted Tab reached the focused webview"
    );

    const reading = (await b.execute(`
      var __name = function (fn) { return fn; };
      (${geometryLib.toString()})();
      var root = document.querySelector(${JSON.stringify(rootSelector)});
      if (!root) throw new Error("Focus audit root not found");
      return (${focusIndicators.toString()})(root, ${JSON.stringify([skip, Boolean(options.menuShot)])});
    `)) as FocusReading;
    console.log(
      `[focus] measured ${reading.checked} controls after trusted Tab (${reading.findings.length} findings)`
    );
    if (options.menuShot && reading.menu) {
      console.log(`[focus] focused menu ${reading.menu}`);
      await shotOf(b, options.menuShot);
    }
    return { status: "measured", ...reading };
  } finally {
    await b.execute(() => {
      const documentState = document as Document & { geometryTab?: AbortController };
      documentState.geometryTab?.abort();
      delete documentState.geometryTab;
      document.documentElement.removeAttribute("data-geometry-tab");
      (document.activeElement as HTMLElement | null)?.blur();
    });
  }
}
