// Plan item 15c: press every control a window offers and assert what each
// press does. The page side (what is offered, what changed) is
// clickables_page.ts; this drives it: each control is pressed from a clean
// window, its outcome read, shot and logged, menus and cascades walked item
// by item (by pointer, and their keys checked), a review cancelled, a
// refusal's words recorded, and the window put back before the next press.
//
// The outcome oracle is the Host's action→outcome table (backend lane, plan
// item 15), read once per run from the WebDriver build's `/wdio/skin-outcomes`
// route (`loadOracle`). A control with no row is read from the DOM: any
// observable outcome passes, none fails.
//
// Guarded controls are listed and their names checked, never pressed: they
// end the session (Exit, Quit, Log Off), take the window away (Minimize,
// Close, a drag or resize grip) or leave the app (a pack's website, the
// docs). Their outcomes are owned by the specs that drive those journeys.

import type { Browser } from "webdriverio";
import { Key, resolveIntent, sleep } from "../walk/helpers.ts";
import { walkRowMenus } from "./clickables_context.ts";
import {
  type Clickable,
  focusOnTarget,
  type MenuShape,
  markMenuItem,
  type PageState,
  readClickables,
  readMenu,
  readState,
  readToastFit,
  TARGET,
  type ToastFit,
} from "./clickables_page.ts";
import { shot } from "./shots.ts";

/** What a press did. */
type Outcome =
  | "windowOpened"
  | "menuOpened"
  | "reviewShown"
  | "dialogShown"
  | "stateToggled"
  | "viewChanged"
  | "toastShown"
  | "focusMoved"
  | "refused"
  | "none";

/** Where a control is: the pack, the window kind, the layout. */
export interface Scope {
  pack: string;
  window: string;
  layout: "authored" | "reflowed" | "fixed";
}

/** The outcome the Host's table expects for one control, when it has a row for it. */
interface Expected {
  outcomes: Outcome[];
  /** The refusal words the Host serves, when it refuses this control here. */
  refusal?: string;
}

/** One row of the Host's outcome table (`/wdio/skin-outcomes`,
 *  `rekindle_node::host::skin::outcome_table::OutcomeRow`). */
interface OutcomeRow {
  /** `SkinAction`'s wire kind, or `app.<control key>`. */
  action: string;
  outcome: { kind: string };
  observed: Outcome[];
  refusedWhen?: string;
}

/** The Host's table, by action, once loaded for this run. */
let outcomeTable: Map<string, OutcomeRow> | undefined;

/** Load the Host's action→outcome table from the WebDriver build's route
 *  (the same port and bearer the session drives). */
async function loadOracle(b: Browser): Promise<void> {
  if (outcomeTable) return;
  const { port, headers } = b.options;
  if (!port) throw new Error("the WebDriver session has no port");
  const response = await fetch(`http://127.0.0.1:${port}/wdio/skin-outcomes`, {
    headers: new Headers(headers),
  });
  if (!response.ok) throw new Error(`skin-outcomes failed with HTTP ${response.status}`);
  const rows = (await response.json()) as OutcomeRow[] | null;
  if (!rows) throw new Error("skin-outcomes: the app Host is still starting");
  outcomeTable = new Map(rows.map((r) => [r.action, r]));
}

/**
 * The Host's action→outcome table (backend lane, plan item 15), looked up
 * for one control: by its served press's kind (`data-skin-action`,
 * `menu:file` → `menu`), else by an app control's key.
 */
function oracle(
  _scope: Scope,
  control: { key: string; action?: string; name: string }
): Expected | undefined {
  const kind = control.action?.split(":")[0];
  const row =
    (kind ? outcomeTable?.get(kind) : undefined) ?? outcomeTable?.get(`app.${control.key}`);
  return row ? { outcomes: row.observed } : undefined;
}

/** The tally one window kind prints (the lead's counts). */
export interface Tally {
  found: number;
  mapped: number;
  passed: number;
  refused: number;
  guarded: number;
  unreachable: number;
  failed: string[];
  refusals: string[];
}

export const newTally = (): Tally => ({
  found: 0,
  mapped: 0,
  passed: 0,
  refused: 0,
  guarded: 0,
  unreachable: 0,
  failed: [],
  refusals: [],
});

const GUARD_ACTIONS = /^(minimize|maximize|close|dragWindow|resize|hideWindow|launchUrl)\b/;
const GUARD_NAMES =
  /^(exit|quit|quit rekindle|log ?off|minimi[sz]e|maximi[sz]e|restore|close|hide)$|website|documentation|report bug/i;

/** Why a control is not pressed, or undefined. */
function guardOf(c: { action?: string; name: string }): string | undefined {
  if (c.action && GUARD_ACTIONS.test(c.action)) return `window or app control (${c.action})`;
  if (GUARD_NAMES.test(c.name.trim())) return `ends the session or leaves the app ("${c.name}")`;
  return undefined;
}

const settle = (b: Browser): Promise<void> => b.pause(350);

/** Put the window back: close every window the press opened, cancel a
 *  review, dismiss dialogs and menus, cancel a started call. */
async function clean(b: Browser, home: string, handles: string[]): Promise<void> {
  for (const h of await b.getWindowHandles()) {
    if (handles.includes(h)) continue;
    await b.switchToWindow(h).catch(() => undefined);
    await b.closeWindow().catch(() => undefined);
  }
  await b.switchToWindow(home);
  await resolveIntent(b, { passphrase: "", cancel: true, appearMs: 200 }).catch(() => "none");
  for (let i = 0; i < 3; i++) {
    const s = (await b.execute(readState)) as PageState;
    if (s.menus === 0 && s.dialogs.length === 0) break;
    await b.keys(Key.Escape);
    await sleep(150);
  }
  const cancel = await b.$(".outgoing-call-panel-cancel");
  if (await cancel.isExisting().catch(() => false)) await cancel.click().catch(() => undefined);
}

/** What changed between two reads, as outcomes. */
function outcomesOf(before: PageState, after: PageState, opened: number): Outcome[] {
  const out: Outcome[] = [];
  if (opened > 0) out.push("windowOpened");
  if (after.intent && !before.intent) out.push("reviewShown");
  if (after.menus > before.menus) out.push("menuOpened");
  if (after.dialogs.length > before.dialogs.length) out.push("dialogShown");
  if (after.toasts.length > before.toasts.length) out.push("toastShown");
  // A target that left the DOM (a closed menu's item, a re-rendered row) toggled nothing.
  if (after.target !== before.target && after.target !== "gone") out.push("stateToggled");
  if (after.view !== before.view) out.push("viewChanged");
  if (out.length === 0 && after.focus !== before.focus) out.push("focusMoved");
  return out.length > 0 ? out : ["none"];
}

/** Read what a press did: poll briefly, since a window or review lands late. */
async function observe(
  b: Browser,
  before: PageState,
  handles: string[]
): Promise<{ outcomes: Outcome[]; after: PageState }> {
  let after = before;
  let outcomes: Outcome[] = ["none"];
  for (let i = 0; i < 8; i++) {
    await settle(b);
    const opened = (await b.getWindowHandles()).filter((h) => !handles.includes(h)).length;
    after = (await b.execute(readState)) as PageState;
    outcomes = outcomesOf(before, after, opened);
    if (outcomes[0] !== "none" && outcomes[0] !== "focusMoved") break;
  }
  return { outcomes, after };
}

/** Judge one press against the oracle (or the DOM), log it, count it. */
function judge(
  scope: Scope,
  tally: Tally,
  what: string,
  c: { key: string; action?: string; name: string; refused?: string; danger: boolean },
  outcomes: Outcome[],
  after: PageState
): void {
  const where = `${scope.pack}/${scope.window}/${scope.layout}`;
  const expected = oracle(scope, c);
  if (expected) tally.mapped++;
  const acted = outcomes.some((o) => ["windowOpened", "reviewShown", "dialogShown"].includes(o));
  let fault: string | undefined;
  if (c.refused !== undefined) {
    tally.refused++;
    tally.refusals.push(`${what} "${c.name}": ${c.refused}`);
    if (acted) fault = `refused ("${c.refused}") but the press acted: ${outcomes.join("+")}`;
    if (expected?.refusal !== undefined && expected.refusal !== c.refused)
      fault = `refusal words "${c.refused}", the Host's table says "${expected.refusal}"`;
  } else if (expected) {
    if (!outcomes.some((o) => expected.outcomes.includes(o)))
      fault = `outcome ${outcomes.join("+")}, the Host's table expects ${expected.outcomes.join("|")}`;
  } else if (outcomes[0] === "none") {
    fault = "no observable outcome (no window, menu, review, dialog, toast, state or view change)";
  }
  if (!fault && c.danger && c.refused === undefined && !outcomes.includes("reviewShown"))
    fault = `destructive, but no intent review appeared (${outcomes.join("+")})`;
  console.log(
    `[clickables] ${where} ${what} key=${c.key} name="${c.name}" action=${c.action ?? "-"} ` +
      `danger=${c.danger} refused=${c.refused ?? "-"} oracle=${expected ? expected.outcomes.join("|") : "dom"} ` +
      `outcome=${outcomes.join("+")} toasts=${JSON.stringify(after.toasts)} dialogs=${JSON.stringify(after.dialogs)} ` +
      `${fault ? `FAIL: ${fault}` : "ok"}`
  );
  if (fault) tally.failed.push(`${where} ${what} "${c.name}" (${c.key}): ${fault}`);
  else tally.passed++;
}

/** A press that showed a toast: each toast lies inside the skin body and
 *  crosses no clickable (Linux critique: toasts covered the buddy list's
 *  Enter/Delete bar and Create Room). Its rects are logged on a failure. */
async function checkToasts(b: Browser, scope: Scope, tally: Tally, what: string): Promise<void> {
  const where = `${scope.pack}/${scope.window}/${scope.layout}`;
  const fits = (await b.execute(readToastFit)) as ToastFit[];
  for (const f of fits) {
    const faults: string[] = [];
    if (!f.body) faults.push("no skin body region holds it");
    if (f.crosses.length > 0) faults.push(`it crosses ${f.crosses.length} clickable(s)`);
    const rects =
      `toast "${f.text}" ${f.rect.join(",")} body ${f.body ? `${f.body.role} ${f.body.rect.join(",")}` : "none"}` +
      ` crosses ${JSON.stringify(f.crosses)}`;
    console.log(`[toast-fit] ${where} ${what}: ${rects} ${faults.length > 0 ? "FAIL" : "ok"}`);
    if (faults.length > 0) tally.failed.push(`${where} ${what}: ${faults.join("; ")}: ${rects}`);
  }
}

/** Log an open menu's shape and check it fits the window and draws its marks. */
function checkMenu(
  scope: Scope,
  tally: Tally,
  path: string,
  m: MenuShape,
  row?: [number, number, number, number]
): void {
  const where = `${scope.pack}/${scope.window}/${scope.layout}`;
  const [x, y, w, h] = m.rect;
  const [vw, vh] = m.viewport;
  console.log(
    `[menu] ${where} ${path}: ${m.entries.length} item(s), ${m.separators} separator(s), box ${m.rect.join(",")} in ${vw}x${vh}, scrolls=${m.scrolls} ` +
      `items=${JSON.stringify(m.entries.map((e) => `${e.role}${e.checked ? `[${e.checked}]` : ""}${e.cascade ? ">" : ""}${e.disabled ? "(off)" : ""} ${e.name}`))}`
  );
  if (x < -1 || y < -1 || x + w > vw + 1 || y + h > vh + 1)
    tally.failed.push(
      `${where} ${path}: the menu box ${m.rect.join(",")} leaves the ${vw}x${vh} window`
    );
  for (const e of m.entries)
    if (e.checked === "true" && !e.markDrawn)
      tally.failed.push(`${where} ${path} > ${e.name}: checked, but no mark is drawn`);
  if (row) {
    const gap = Math.max(row[1] - (y + h), y - (row[1] + row[3]), 0);
    if (gap > 24)
      tally.failed.push(`${where} ${path}: the context menu opens ${gap}px from its row`);
  }
}

/** How a walk reopens the menu it is in: the press on the title or row, then the cascades. */
type Reopen = () => Promise<boolean>;

/** Open the cascade `key` of the newest menu by keyboard, and check its keys: the
 *  back arrow and Escape close only the cascade, focus on its item. */
async function openCascade(
  b: Browser,
  scope: Scope,
  tally: Tally,
  path: string,
  key: string
): Promise<boolean> {
  if (!(await b.execute(markMenuItem, key))) return false;
  await (await b.$(`[${TARGET}]`)).moveTo().catch(() => undefined);
  const before = ((await b.execute(readState)) as PageState).menus;
  await b.execute(() =>
    (document.querySelector("[data-clk-target]") as HTMLElement | null)?.focus()
  );
  await b.keys(Key.ArrowRight);
  await settle(b);
  const opened = ((await b.execute(readState)) as PageState).menus > before;
  if (!opened) {
    tally.failed.push(
      `${scope.pack}/${scope.window}/${scope.layout} ${path}: ArrowRight did not open the cascade`
    );
    return false;
  }
  for (const k of [Key.ArrowLeft, Key.Escape]) {
    await b.keys(k);
    await settle(b);
    const s = (await b.execute(readState)) as PageState;
    const back = (await b.execute(focusOnTarget)) as boolean;
    if (s.menus !== before || !back)
      tally.failed.push(
        `${scope.pack}/${scope.window}/${scope.layout} ${path}: ${k === Key.Escape ? "Escape" : "ArrowLeft"} left ${s.menus} menu(s) open (want ${before}), focus on its item=${back}`
      );
    await b.keys(Key.ArrowRight);
    await settle(b);
  }
  return ((await b.execute(readState)) as PageState).menus > before;
}

/** Walk the newest open menu: every item pressed from a fresh open, cascades recursed. */
async function walkMenu(
  b: Browser,
  scope: Scope,
  tally: Tally,
  home: string,
  path: string,
  reopen: Reopen,
  row?: [number, number, number, number]
): Promise<void> {
  let shape = (await b.execute(readMenu)) as MenuShape | null;
  if (!shape && (await reopen())) shape = (await b.execute(readMenu)) as MenuShape | null;
  if (!shape) {
    tally.failed.push(`${scope.pack}/${scope.window}/${scope.layout} ${path}: no menu is open`);
    return;
  }
  checkMenu(scope, tally, path, shape, row);
  await shot(`${scope.pack}-${scope.window}-${scope.layout}-${path}-open`);
  for (const entry of shape.entries) {
    const here = `${path} > ${entry.name}`;
    tally.found++;
    const guard = guardOf({ name: entry.name });
    if (guard) {
      tally.guarded++;
      console.log(
        `[clickables] ${scope.pack}/${scope.window}/${scope.layout} menu ${here}: guarded, ${guard}`
      );
      continue;
    }
    await clean(b, home, await b.getWindowHandles());
    if (!(await reopen())) {
      tally.failed.push(
        `${scope.pack}/${scope.window}/${scope.layout} ${here}: the menu would not reopen`
      );
      continue;
    }
    if (entry.cascade) {
      if (await openCascade(b, scope, tally, here, entry.key))
        await walkMenu(
          b,
          scope,
          tally,
          home,
          here,
          async () => (await reopen()) && openCascade(b, scope, tally, here, entry.key)
        );
      continue;
    }
    const handles = await b.getWindowHandles();
    if (!(await b.execute(markMenuItem, entry.key))) {
      tally.failed.push(
        `${scope.pack}/${scope.window}/${scope.layout} ${here}: the item is gone on reopen`
      );
      continue;
    }
    const before = (await b.execute(readState)) as PageState;
    await (await b.$(`[${TARGET}]`))
      .click()
      .catch((e: Error) =>
        console.log(`[clickables] ${here}: press failed: ${e.message.split("\n")[0]}`)
      );
    // The menu closing is no outcome: what the item did is.
    const { outcomes, after } = await observe(b, before, handles);
    if (outcomes.includes("toastShown")) await checkToasts(b, scope, tally, `menu ${here}`);
    await shot(`${scope.pack}-${scope.window}-${scope.layout}-${here}`);
    const refused = entry.disabled ? "disabled in the menu" : undefined;
    judge(
      scope,
      tally,
      `menu ${here}`,
      { key: entry.key, name: entry.name, refused, danger: entry.danger },
      outcomes,
      after
    );
    await clean(b, home, handles);
  }
}

/** Re-read the window's controls and mark `key` to be pressed; false when it is gone. */
async function marked(b: Browser, key: string): Promise<boolean> {
  const controls = (await b.execute(readClickables, key)) as Clickable[];
  return controls.some((c) => c.key === key);
}

/** Press `key` (re-read from the page), by pointer or a right press (a contextmenu event). */
async function pressKey(b: Browser, key: string, right = false): Promise<boolean> {
  if (!(await marked(b, key))) return false;
  if (right) {
    // The driver's pointer presses fire no contextmenu event: the right
    // press is that event, inside the control, as the other specs send it.
    await b.execute(() => {
      const el = document.querySelector<HTMLElement>("[data-clk-target]");
      const r = el?.getBoundingClientRect();
      if (!el || !r) return;
      const at = {
        clientX: r.x + Math.min(8, r.width / 2),
        clientY: r.y + Math.min(8, r.height / 2),
      };
      el.dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, ...at })
      );
    });
    return true;
  }
  await (await b.$(`[${TARGET}]`))
    .click()
    .catch((e: Error) =>
      console.log(`[clickables] press ${key} failed: ${e.message.split("\n")[0]}`)
    );
  return true;
}

/**
 * Press every control in the window `b` is in (`scope` names it), each from
 * a clean window: menus and cascades walked, reviews cancelled, refusals
 * recorded, rows' context menus opened by a contextmenu event on them. Returns the tally.
 */
export async function walkWindow(
  b: Browser,
  scope: Scope,
  tally: Tally = newTally()
): Promise<Tally> {
  await loadOracle(b);
  const home = await b.getWindowHandle();
  const where = `${scope.pack}/${scope.window}/${scope.layout}`;
  const controls = (await b.execute(readClickables, "")) as Clickable[];
  console.log(
    `[clickables] ${where}: ${controls.length} control(s): ${JSON.stringify(controls.map((c) => `${c.kind} ${c.key}`))}`
  );
  await shot(`${scope.pack}-${scope.window}-${scope.layout}-start`);
  for (const [i, c] of controls.entries()) {
    tally.found++;
    const guard = guardOf(c);
    if (guard) {
      tally.guarded++;
      console.log(
        `[clickables] ${where} ${c.kind} key=${c.key} name="${c.name}": guarded, ${guard}`
      );
      continue;
    }
    if (!c.reachable) {
      tally.unreachable++;
      console.log(
        `[clickables] ${where} ${c.kind} key=${c.key} name="${c.name}" box ${c.rect.join(",")}: a press at its centre lands on another element`
      );
    }
    const handles = await b.getWindowHandles();
    await clean(b, home, handles);
    if (!(await marked(b, c.key))) {
      console.log(
        `[clickables] ${where} ${c.key}: gone after an earlier press (the window changed view)`
      );
      tally.found--;
      continue;
    }
    const before = (await b.execute(readState)) as PageState;
    await pressKey(b, c.key);
    const { outcomes, after } = await observe(b, before, handles);
    if (outcomes.includes("toastShown")) await checkToasts(b, scope, tally, `${c.kind} ${c.key}`);
    await shot(`${scope.pack}-${scope.window}-${scope.layout}-${i}-${c.key}`);
    judge(scope, tally, c.kind, c, outcomes, after);
    if (outcomes.includes("menuOpened")) {
      // A menu title: Escape returns focus to it, then every item.
      await b.keys(Key.Escape);
      await settle(b);
      await marked(b, c.key);
      if (!((await b.execute(focusOnTarget)) as boolean))
        tally.failed.push(`${where} ${c.key}: Escape did not return focus to the menu's title`);
      await walkMenu(b, scope, tally, home, c.name || c.key, async () => {
        await pressKey(b, c.key);
        await settle(b);
        return ((await b.execute(readState)) as PageState).menus > 0;
      });
    }
    if (c.kind === "row" || c.kind === "skinNode") {
      // Its context menu, if it has one.
      await clean(b, home, await b.getWindowHandles());
      const was = (await b.execute(readState)) as PageState;
      await pressKey(b, c.key, true);
      await settle(b);
      const now = (await b.execute(readState)) as PageState;
      if (now.menus > was.menus)
        await walkMenu(
          b,
          scope,
          tally,
          home,
          `${c.name || c.key} (context)`,
          async () => {
            await pressKey(b, c.key, true);
            await settle(b);
            return ((await b.execute(readState)) as PageState).menus > 0;
          },
          c.rect
        );
    }
    await clean(b, home, handles);
  }
  // The row targets' context menus, against their builders and the Host's contextMenu row.
  await clean(b, home, await b.getWindowHandles());
  await walkRowMenus(b, scope, tally, outcomeTable?.get("contextMenu")?.observed);
  return tally;
}

/** Print one window kind's counts, and every failure and refusal, then answer the failures. */
export function report(label: string, t: Tally): string[] {
  console.log(
    `[clickables-count] ${label}: found=${t.found} mapped=${t.mapped} passed=${t.passed} refused=${t.refused} guarded=${t.guarded} unreachable=${t.unreachable} failed=${t.failed.length}`
  );
  for (const r of t.refusals) console.log(`[clickables-refusal] ${label}: ${r}`);
  for (const f of t.failed) console.log(`[clickables-fail] ${label}: ${f}`);
  return t.failed;
}
