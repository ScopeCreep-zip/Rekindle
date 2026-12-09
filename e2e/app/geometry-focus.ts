import { type Browser, Key } from "webdriverio";
import { waitUntil } from "../walk/helpers.ts";
import { type FocusReading, focusIndicators, geometryLib } from "./geometry-page.ts";
import { shotOf } from "./shots.ts";

type FocusAudit =
  | ({ status: "measured" } & FocusReading)
  | { status: "not measurable here"; reason: string };

export interface FocusOptions {
  menuShot?: string;
}

type AuditDocument = Document & {
  geometryFocus?: { listeners: AbortController; start: HTMLElement };
};

const GTK_FOCUS_REFUSAL =
  /The selected GTK window did not take keyboard focus when presented[^\n]*?(?= when running "|$)/;

/** Use the driver's native keyboard path. Linux presents the selected
 * toplevel and waits for GTK keyboard focus. On Mac the launcher gives the
 * app the front, and the page must confirm it holds keyboard focus. */
export async function auditFocus(
  b: Browser,
  rootSelector: string,
  skip: string[],
  options: FocusOptions = {}
): Promise<FocusAudit> {
  try {
    await b.execute(() => {
      const listeners = new AbortController();
      const start = document.createElement("span");
      // Start before the app's tab order, with a DOM target even when the
      // selected webview opens with body focus. GTK can use a bare Tab for
      // widget traversal. The driver's native Tab establishes keyboard modality.
      start.tabIndex = -1;
      start.style.position = "fixed";
      start.style.opacity = "0";
      (document as AuditDocument).geometryFocus = { listeners, start };
      document.documentElement.removeAttribute("data-geometry-tab");
      document.addEventListener(
        "keydown",
        (event) => {
          if (event.key === "Tab" && event.isTrusted && document.hasFocus()) {
            document.documentElement.setAttribute("data-geometry-tab", "");
          }
        },
        { capture: true, signal: listeners.signal }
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
      document.addEventListener("focus", keepTab, { capture: true, signal: listeners.signal });
      document.addEventListener("focusin", keepTab, { capture: true, signal: listeners.signal });
      document.body.prepend(start);
      start.focus({ preventScroll: true });
    });
    try {
      await b.keys(Key.Tab);
    } catch (error) {
      const reason = String(error).match(GTK_FOCUS_REFUSAL)?.[0];
      if (reason && !(await b.execute(() => document.hasFocus()))) {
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
      document.geometryFocus.start.remove();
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
      const documentState = document as AuditDocument;
      documentState.geometryFocus?.listeners.abort();
      documentState.geometryFocus?.start.remove();
      delete documentState.geometryFocus;
      document.documentElement.removeAttribute("data-geometry-tab");
      (document.activeElement as HTMLElement | null)?.blur();
    });
  }
}
