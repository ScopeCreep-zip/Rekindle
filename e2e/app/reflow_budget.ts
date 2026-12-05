import type { Browser } from "webdriverio";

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
 * Where the laid body drifts from the Host's budget by more than 1 px. The
 * title, tabs and actions rows come from the pack's served nodes alone, so
 * they match in every window; the content and composer rows also hold the
 * app's state, and the budget is the busiest state (a group conversation),
 * so they match in the group chat and are at most the budget elsewhere. A
 * body taller than its budget is an outer scroll at the floor.
 */
export function budgetFaults(drift: BudgetDrift, busiest: boolean): string[] {
  const faults: string[] = [];
  for (const s of drift.sections) {
    const exact = busiest || !["content", "composer"].includes(s.section);
    if (exact ? Math.abs(s.laid - s.served) > 1 : s.laid > s.served + 1)
      faults.push(`${s.section} laid ${s.laid} px, Host budget ${s.served} px at ${drift.width}`);
  }
  const { laid, served } = drift.body;
  if (busiest ? Math.abs(laid - served) > 1 : laid > served + 1)
    faults.push(`body laid ${laid} px, Host budget ${served} px at ${drift.width}`);
  return faults;
}
