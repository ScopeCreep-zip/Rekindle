// What a served skin node's own data says (plan SK2-A5): its triggers'
// pointer events and press, its right-click menu, its role and action as
// stable attributes, and the tree's parents and views. Pure reads of the
// served tree, shared by the window's nodes (SkinTreeWindow).

import type {
  EngineMenu,
  NodeLabel,
  NodeTrigger,
  ReflowNode,
  ShellNode,
  SkinAction,
  SkinEvent,
  ViewKey,
} from "../../ipc/commands/dto_skin_tree";

/**
 * Whether a node of `role` takes pointer input of its own: the shell's
 * fields, views and menu bar (Rust's `NodeRole::takes_input`, which a
 * rekindle-skin test checks against this list). Any other node takes a
 * press only through its triggers; one with none passes it through
 * (skin-tree.css). A slot's box passes it too, and the part the shell
 * mounts in it takes its own, so a slot never covers the pack's controls
 * (Space Cowboy's typing notice over its logo) and its part's controls are
 * reached (Linux dom48b: Symbiosis's group chat Call and Leave fell to
 * WindowDraggerTop).
 */
export function takesInput(role: ShellNode["role"]): boolean {
  return [
    "nameField",
    "statusText",
    "statusList",
    "menuBar",
    "views",
    "view",
    "adArea",
    "infoView",
  ].includes(role.kind);
}

export function hasFriendsView(nodes: ShellNode[]): boolean {
  return nodes.some(
    (n) => (n.role.kind === "view" && n.role.key === "friends") || hasFriendsView(n.children ?? [])
  );
}

export function parents(
  nodes: ShellNode[],
  into = new Map<string, ShellNode>()
): Map<string, ShellNode> {
  for (const n of nodes) {
    for (const c of n.children ?? []) into.set(c.id, n);
    parents(n.children ?? [], into);
  }
  return into;
}

/** The pointer and keyboard events a node's triggers listen to. */
export type PointerEvent = "click" | "doubleClick" | "leftDown" | "rightDown" | "rightClick";

export function pointerTriggers(n: ShellNode, on: PointerEvent): NodeTrigger[] {
  return (n.triggers ?? []).filter((t) => t.on.kind === on);
}

export function isPointer(on: SkinEvent): on is { kind: PointerEvent } {
  return (
    on.kind === "click" ||
    on.kind === "doubleClick" ||
    on.kind === "leftDown" ||
    on.kind === "rightDown" ||
    on.kind === "rightClick"
  );
}

/** Whether any node under `n` takes a press (its own pointer trigger),
 *  menu titles included: a control inside `n`. */
export function holdsControls(n: ShellNode): boolean {
  return (n.children ?? []).some(
    (c) =>
      c.disabledReason !== undefined ||
      (c.triggers ?? []).some((t) => isPointer(t.on)) ||
      holdsControls(c)
  );
}

/** Whether a node under `n` takes a press but is no menu title: what an
 *  ARIA menubar may not own (Onyx lays its tab strip inside its MenuBar). */
export function holdsNonMenuControls(n: ShellNode): boolean {
  return (n.children ?? []).some(
    (c) =>
      (c.role.kind !== "menuTitle" &&
        (c.disabledReason !== undefined || pressAction(c) !== undefined)) ||
      holdsNonMenuControls(c)
  );
}

/** The node's own press (click or button down, not the window drag or a
 *  resize): what it does, for its accessible name and `data-skin-action`. */
export function pressAction(n: ShellNode): SkinAction | undefined {
  return (n.triggers ?? []).find(
    (t) =>
      (t.on.kind === "click" || t.on.kind === "leftDown" || t.on.kind === "doubleClick") &&
      t.run.kind !== "dragWindow" &&
      t.run.kind !== "resize"
  )?.run;
}

/** All popup targets, including presses that also perform another action. */
export function popupTargets(n: ShellNode): string | undefined {
  const names = (n.triggers ?? []).flatMap(({ on, run }) =>
    isPointer(on) && run.kind === "launchPopup" ? [run.arg.popup] : []
  );
  return names.length ? names.join(" ") : undefined;
}

export function rightMenu(n: ShellNode): EngineMenu | undefined {
  const t = (n.triggers ?? []).find(
    (t) =>
      (t.on.kind === "rightClick" || t.on.kind === "rightDown") &&
      (t.run.kind === "menu" || t.run.kind === "contextMenu")
  );
  return t && (t.run.kind === "menu" || t.run.kind === "contextMenu") ? t.run.arg : undefined;
}

/** `kind[:key]`: the served role, stable across every pack and window. */
/**
 * The Host's inset of `n` as the custom properties its rules read: a text
 * field's left and right (plan SK5), an InfoView's top, and the stop its
 * text ends at (plan SK15 `maxWidth`: served, never read, so Alloy's name
 * ran into its status edit at 400 x 900, Linux skc46t).
 */
export function insetStyle(n: ShellNode): Record<string, string> | undefined {
  const i = n.inset;
  const px = (v = 0) => `${v}px`;
  return (
    i && {
      "--field-inset-left": px(i.left),
      "--field-inset-right": px(i.right),
      "--field-inset-top": px(i.top),
      ...(i.maxWidth === undefined ? {} : { "--field-max-width": px(i.maxWidth) }),
    }
  );
}

export function roleAttr(n: ShellNode): string {
  const r = n.role;
  return "key" in r ? `${r.kind}:${r.key}` : r.kind;
}

/** `kind[:arg]` of an action, its argument when that is a plain name. */
export function actionAttr(a: SkinAction | undefined): string | undefined {
  if (!a) return undefined;
  return "arg" in a && typeof a.arg === "string" ? `${a.kind}:${a.arg}` : a.kind;
}

/**
 * What the `on` event runs on `n`, in served order, less a menu the shell
 * opens itself in that event (a served menu: Kobalte, `opensItself`).
 */
export function runsOf(
  n: ShellNode,
  on: PointerEvent,
  opensItself: (a: SkinAction) => boolean
): SkinAction[] {
  return pointerTriggers(n, on)
    .map((t) => t.run)
    .filter((a) => !opensItself(a));
}

/**
 * What a keyboard press (Enter, Space) on `n` runs: what a user's click
 * runs, in the same order. A click fires the press down, then the click
 * (`leftDown`'s actions, then `click`'s); a node that listens for neither
 * is pressed by its double-click. The window's drag and resize grips are
 * pointer gestures, never a key's (Combat's Info switch: `groupPage`, then
 * `launchPopup`; a key ran only the first).
 */
export function keyPressRuns(n: ShellNode, opensItself: (a: SkinAction) => boolean): SkinAction[] {
  const click = [...runsOf(n, "leftDown", opensItself), ...runsOf(n, "click", opensItself)];
  const runs = click.length > 0 ? click : runsOf(n, "doubleClick", opensItself);
  return runs.filter((a) => a.kind !== "dragWindow" && a.kind !== "resize");
}

/**
 * Whether `n` is the tab of the tree's shown view `view` (T11): the one tab that draws its
 * chosen look, the Host's `[data-selected]` rule (its Selected art, else its Down art: Xfire's
 * sticky tab buttons), and its glyph's selected face. Every other tab draws its own state.
 */
export function selectedTab(n: ShellNode, view: ViewKey): boolean {
  return n.role.kind === "tab" && n.role.key === view;
}

/**
 * The label a node draws when the Host serves it as `show` (ADR 0024):
 * laid authored (`undefined`) or as an Icon, its own label with its glyph;
 * as Text, its words alone (Linux crit49: Simple X's reflowed
 * `XfireMenuText` drew its authored Rekindle mark beside the Logo's and left
 * the first menu unlabelled); in any other show, none.
 */
export function drawnLabel(
  label: NodeLabel | undefined,
  show: ReflowNode["show"] | undefined
): NodeLabel | undefined {
  if (!label || (show !== undefined && show !== "text" && show !== "icon")) return undefined;
  if (show !== "text" || label.glyph === undefined) return label;
  const { glyph: _glyph, ...words } = label;
  return words;
}
