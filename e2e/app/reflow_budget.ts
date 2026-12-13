import type { Browser } from "webdriverio";
import { press, waitUntil } from "../walk/helpers.ts";

/**
 * The reflowed body as laid against the budget the Host serves for it at the
 * window's floor width (`SkinReflow.budget`, `rekindle_skin::skin_tree::
 * reflow_rows`), from which the Host decides the window floor. Each drawn
 * section's block size and the body's scroll height, laid and served; empty
 * when the window lays no reflow or no budget at this width.
 */
export interface BudgetDrift {
  width: number;
  body: { laid: number; served: number };
  sections: { section: string; laid: number; served: number }[];
}

export async function budgetDrift(b: Browser): Promise<BudgetDrift | undefined> {
  return (await b.execute(async () => {
    const body = document.querySelector<HTMLElement>(".skin-reflow-body");
    const frame = document.querySelector(".app-frame[data-skin-frame]");
    if (!body || !frame) return undefined;
    const kind = frame.getAttribute("data-skin-frame");
    const w = window as unknown as {
      __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
    };
    type Shell = {
      window: string;
      popup?: unknown;
      reflow?: {
        budget?: { width: number; height: number; sections: { section: string; height: number }[] };
      };
    };
    const done = (await w.__TAURI_INTERNALS__.invoke("get_skin", { id: null })) as {
      value: { shells?: Shell[] };
    };
    const budget = done.value.shells?.find((s) => s.window === kind && !s.popup)?.reflow?.budget;
    if (!budget || Math.round(globalThis.innerWidth) !== budget.width) return undefined;
    const laid = (section: string): number => {
      const el =
        section === "title"
          ? document.querySelector<HTMLElement>(".skin-reflow-titlebar")
          : document.querySelector<HTMLElement>(
              `.skin-reflow-section[data-reflow-section="${section}"]`
            );
      return el ? el.getBoundingClientRect().height : 0;
    };
    return {
      width: budget.width,
      body: { laid: body.scrollHeight, served: budget.height },
      sections: budget.sections.map((s) => ({
        section: s.section,
        laid: Math.round(laid(s.section)),
        served: s.height,
      })),
    };
  })) as BudgetDrift | undefined;
}

/**
 * Show the page the Host's budget is for (`ReflowBudget.view`: a window with
 * pages is budgeted on its tallest, which its floor holds) by pressing that
 * page's tab, so the drift is read on the page it describes (Linux #83: the
 * buddy list on its friends page laid a row less than the communities
 * page's budget). A window without pages is left as it is.
 */
export async function showBudgetPage(b: Browser): Promise<void> {
  const view = (await b.execute(async () => {
    const kind = document
      .querySelector(".app-frame[data-skin-frame]")
      ?.getAttribute("data-skin-frame");
    const w = window as unknown as {
      __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
    };
    const done = (await w.__TAURI_INTERNALS__.invoke("get_skin", { id: null })) as {
      value: {
        shells?: { window: string; popup?: unknown; reflow?: { budget?: { view?: string } } }[];
      };
    };
    return (
      done.value.shells?.find((s) => s.window === kind && !s.popup)?.reflow?.budget?.view ?? null
    );
  })) as string | null;
  if (!view) return;
  // The page shows when its own view or button row does.
  const page = `[data-skin-role="view:${view}"], [data-skin-role="buttonRow:${view}"]`;
  const pageShown = () =>
    b.execute(
      (sel: string) => Array.from(document.querySelectorAll(sel)).some((e) => e.checkVisibility()),
      page
    );
  // A window already on the page (Combat's buddy list, which has no tabs)
  // has nothing to press.
  if (await pageShown()) return;
  const tab = `[data-skin-role="tab:${view}"]`;
  let pressed = false;
  for (const t of await b.$$(tab)) {
    if (await t.isDisplayed()) {
      // The pack's tabs act on their press (`leftDown`): a WebDriver click
      // sends Mac WebKit no pointerdown, so the tab never ran (2026-12-12).
      await press(b, t);
      pressed = true;
      break;
    }
  }
  if (!pressed) throw new Error(`the budget's page "${view}" has no tab shown`);
  await waitUntil(pageShown, 10_000, `the "${view}" page never showed after its tab was pressed`);
}

/**
 * Where the laid body drifts from the Host's budget by more than 1 px. The
 * title, tabs and actions rows come from the pack's served nodes alone, so
 * they match in every window; the content and composer rows also hold the
 * app's state, and the budget is the busiest state (a group conversation),
 * so they match when the fullest layout is required and are at most the budget elsewhere. A
 * body taller than its budget is an outer scroll at the floor.
 */
export function budgetFaults(drift: BudgetDrift, exactContent: boolean): string[] {
  const faults: string[] = [];
  for (const s of drift.sections) {
    const exact = exactContent || !["content", "composer"].includes(s.section);
    if (exact ? Math.abs(s.laid - s.served) > 1 : s.laid > s.served + 1)
      faults.push(`${s.section} laid ${s.laid} px, Host budget ${s.served} px at ${drift.width}`);
  }
  const { laid, served } = drift.body;
  if (exactContent ? Math.abs(laid - served) > 1 : laid > served + 1)
    faults.push(`body laid ${laid} px, Host budget ${served} px at ${drift.width}`);
  return faults;
}

/** At the floor, the static chrome and its label ink are inside the visible body. */
export async function floorClipFaults(b: Browser): Promise<string[]> {
  return await b.execute(() => {
    const body = document.querySelector(".skin-reflow-body");
    if (!body) return ["Missing reflowed body"];
    const port = body.getBoundingClientRect();
    const outside = (box: DOMRect, bounds: DOMRect) =>
      box.left < bounds.left - 1 ||
      box.right > bounds.right + 1 ||
      box.top < bounds.top - 1 ||
      box.bottom > bounds.bottom + 1;
    const faults: string[] = [];
    const chrome = body.querySelectorAll(
      ":is(.skin-reflow-head, .skin-reflow-foot, [data-reflow-section=composer]) [data-skin-node]"
    );
    for (const node of chrome) {
      if (!node.checkVisibility()) continue;
      const box = node.getBoundingClientRect();
      const id = node.getAttribute("data-skin-node");
      if (outside(box, port)) faults.push(`${id}: outside the body`);
      if (!node.matches('[data-reflow-show="text"]:not([data-reflow-art])')) continue;
      const label = node.querySelector(":scope > .skin-reflow-label, :scope > .skin-node-label");
      if (!label) continue;
      const ink = document.createRange();
      ink.selectNodeContents(label.firstElementChild ?? label);
      if (Array.from(ink.getClientRects()).some((rect) => outside(rect, box))) {
        faults.push(`${id}: caption outside its control`);
      }
    }
    return faults;
  });
}
