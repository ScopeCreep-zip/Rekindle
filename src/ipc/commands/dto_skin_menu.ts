/**
 * The Host's menu model (menu audit §4, plan item 14): one recursive, tagged
 * tree per engine menu, with stable item ids, the target an item acts on,
 * the selection it shows and the Host's availability verdict in its own
 * words. Mirrors `rekindle_types::dto::skin_menu::MenuNode` (serde
 * `tag = "kind"`, `rename_all = "camelCase"`), which the Host serves beside
 * the flat `MenuItem` rows as `EngineMenuItems.nodes`.
 *
 * Until the Host serves `nodes`, `menuNodes` builds the same tree from the
 * flat rows, so every renderer draws one shape. The frontend decides
 * nothing here: a refusal, a check or a selection is shown as served; the
 * flat rows carry none, so none is invented for them (the status radio's
 * selection is the Host's own answer, `authState.status`, passed in).
 *
 * `Run` is what selecting an item does: a `SkinAction` the window's
 * dispatcher runs for a served menu; an app menu (a buddy, channel or member
 * row) builds the same tree around its own handlers.
 */

import type { Capability, EngineMenu, MenuItem, SkinAction } from "./dto_skin_tree";
import type { SessionStatus } from "./types";

/** What an item acts on, as the Host resolved it: the outcome oracle and the
 *  logs name it; selecting the item runs `run`, which already carries it. */
export type MenuTarget =
  | { kind: "window" }
  | { kind: "friend"; key: string }
  | { kind: "group"; id: string }
  | { kind: "community"; id: string }
  | { kind: "channel"; communityId: string; channelId: string }
  | { kind: "member"; communityId: string; pseudonymKey: string }
  | { kind: "server"; gameId: number; address: string };

interface NodeBase {
  /** Stable within the window's menu, across re-serves (`file.addFriend`,
   *  `member.roles.<roleId>`): the renderer keys rows by it and the real-app
   *  suite names outcomes by it. */
  id: string;
  label: string;
  /** The Host's words for why this item cannot run now; present means
   *  unavailable. The item stays listed (never-hide) and shows them. */
  refusal?: string | null;
  /** Destroys something: the Host routes it through its intent review. */
  danger?: boolean;
  /** Bound by `bindMenu` from `actsOn` and the window's live target. */
  target?: MenuTarget;
  /** What the item acts on, served with the shape (`TargetKind`). */
  actsOn?: TargetKind;
  /** The capability whose refusal disables it: its words are the refusal. */
  needs?: Capability;
}

/** `TargetKind`: the shape's half of a `MenuTarget`. */
export type TargetKind = "window" | "friend" | "group" | "community" | "server";

/** `MenuLive`: a window's menu live values, carried on its signals. */
export interface MenuLive {
  /** Each radio group's chosen value, by group id (`status`, `skin`). */
  selected: Record<string, string>;
  /** Each check's state, by its id's last segment (`alwaysOnTop`). */
  checked: Record<string, boolean>;
  /** The options of each radio group the Host lists live (`skin`). */
  choices: Record<string, MenuRadioOption<SkinAction>[]>;
  target?: MenuTarget;
}

/** A plain command. */
export interface MenuActionNode<Run> extends NodeBase {
  kind: "action";
  run: Run;
}

/** An independent on/off state (Always on Top, Mute Microphone, a role). */
export interface MenuCheckboxNode<Run> extends NodeBase {
  kind: "checkbox";
  checked: boolean;
  /** Runs the toggle; the Host answers with the new `checked`. */
  run: Run;
}

/** One choice of a radio group. */
export interface MenuRadioOption<Run> extends NodeBase {
  value: string;
  run: Run;
}

/** Mutually exclusive choices (status, a channel's notifications, a skin). */
export interface MenuRadioGroupNode<Run> {
  kind: "radioGroup";
  id: string;
  /** The group's accessible name ("Status", "Notifications"). */
  label?: string;
  /** The chosen option's `value`, as the Host holds it; null for none. */
  selected: string | null;
  options: MenuRadioOption<Run>[];
  /** The Host's words for why no option can be chosen now. */
  refusal?: string | null;
}

/** A cascade. */
export interface MenuSubmenuNode<Run> extends NodeBase {
  kind: "submenu";
  items: MenuNode<Run>[];
}

interface MenuSeparatorNode {
  kind: "separator";
  id: string;
}

export type MenuNode<Run = SkinAction> =
  | MenuActionNode<Run>
  | MenuCheckboxNode<Run>
  | MenuRadioGroupNode<Run>
  | MenuSubmenuNode<Run>
  | MenuSeparatorNode;

/** The selections a flat menu cannot carry, from the Host's own state. */
export interface LegacySelection {
  status?: SessionStatus;
}

const slug = (label: string): string =>
  label
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");

/**
 * The tree for one engine menu: the Host's `nodes` when it serves them,
 * else the flat rows (`apart` → a separator; a run of `setStatus` rows → the
 * one Status radio group, its selection the Host's current status).
 */
export function menuNodes(
  menu: EngineMenu,
  items: MenuItem[],
  nodes: MenuNode[] | undefined,
  selection: LegacySelection = {}
): MenuNode[] {
  if (nodes) return nodes;
  const out: MenuNode[] = [];
  let status: MenuRadioGroupNode<SkinAction> | undefined;
  items.forEach((item, i) => {
    if (item.apart && out.length > 0) {
      out.push({ kind: "separator", id: `${menu}.sep${i}` });
      status = undefined;
    }
    const id = `${menu}.${slug(item.label) || i}`;
    if (item.run.kind === "setStatus") {
      if (!status) {
        status = {
          kind: "radioGroup",
          id: `${menu}.status`,
          label: "Status",
          selected: selection.status ?? null,
          options: [],
        };
        out.push(status);
      }
      status.options.push({ id, label: item.label, value: item.run.arg, run: item.run });
      return;
    }
    status = undefined;
    out.push({ kind: "action", id, label: item.label, run: item.run, danger: item.danger });
  });
  return out;
}

/**
 * `nodes` with the window's live values (`rekindle_types::dto::skin_menu_node::bind`,
 * mirrored): each radio group's selection and live options, each check's
 * state, each item's target, and the refusal words of the capability it
 * needs while that capability is refused. Nothing is decided here.
 */
export function bindMenu(
  nodes: MenuNode[],
  live: MenuLive | undefined,
  refusal: (c: Capability) => string | undefined
): MenuNode[] {
  if (!live) return nodes;
  const base = <T extends NodeBase>(n: T): T => ({
    ...n,
    refusal: n.needs ? (refusal(n.needs) ?? null) : n.refusal,
    target:
      n.actsOn === "window"
        ? { kind: "window" }
        : n.actsOn && live.target?.kind === n.actsOn
          ? live.target
          : n.target,
  });
  return nodes.map((n): MenuNode => {
    switch (n.kind) {
      case "action":
        return base(n);
      case "checkbox":
        return { ...base(n), checked: live.checked[n.id.split(".").pop() ?? n.id] ?? false };
      case "radioGroup":
        return {
          ...n,
          selected: live.selected[n.id] ?? null,
          options: n.options.length > 0 ? n.options : (live.choices[n.id] ?? []),
        };
      case "submenu":
        return { ...base(n), items: bindMenu(n.items, live, refusal) };
      case "separator":
        return n;
    }
  });
}
