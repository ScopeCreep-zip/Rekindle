/**
 * The Host's menu model (menu audit §4, plan item 14): one recursive, tagged
 * tree per engine menu, with stable item ids, the target an item acts on,
 * the selection it shows and the Host's availability verdict in its own
 * words. Mirrors `rekindle_types::dto::skin_menu::MenuNode` (serde
 * `tag = "kind"`, `rename_all = "camelCase"`).
 *
 * `Run` is what selecting an item does: a `SkinAction` the window's
 * dispatcher runs for a served menu; an app menu (a buddy, channel or member
 * row) builds the same tree around its own handlers.
 */

import type { Capability, SkinAction } from "./dto_skin_tree";

/** What an item acts on, as the Host resolved it: the outcome oracle and the
 *  logs name it; selecting the item runs `run`, which already carries it. */
type MenuTarget =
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
type TargetKind = "window" | "friend" | "group" | "community" | "server";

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
interface MenuRadioOption<Run> extends NodeBase {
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

/**
 * `nodes` with the window's live values (`rekindle_types::dto::skin_menu_node::bind`,
 * mirrored): each radio group's selection and live options, each check's
 * state, each item's target, and the refusal words of the capability it
 * needs while that capability is refused. Nothing is decided here.
 */
export function bindMenu(
  nodes: MenuNode[],
  live: MenuLive | undefined,
  refusal: (c: Capability) => string | undefined,
  actionRefusal: (action: SkinAction) => string | undefined
): MenuNode[] {
  if (!live) return nodes;
  const base = <T extends NodeBase & { run?: SkinAction }>(n: T): T => ({
    ...n,
    refusal: (n.run && actionRefusal(n.run)) ?? (n.needs ? refusal(n.needs) : n.refusal),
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
          options: (n.options.length > 0 ? n.options : (live.choices[n.id] ?? [])).map(base),
        };
      case "submenu":
        return { ...base(n), items: bindMenu(n.items, live, refusal, actionRefusal) };
      default:
        return n;
    }
  });
}
