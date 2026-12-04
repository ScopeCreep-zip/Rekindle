import { createContext, type JSX, useContext } from "solid-js";
import { bindMenu, type MenuNode, menuNodes } from "../../ipc/commands/dto_skin_menu";
import type {
  EngineMenu,
  ReflowNode,
  ShellNode,
  SkinAction,
  SkinShell,
} from "../../ipc/commands/dto_skin_tree";
import { authState } from "../../stores/auth.store";
import { skinSignals } from "../../stores/skin-signals.store";
import type { TreeState } from "./signalEffects";
import type { TreePieces } from "./tree_pieces";

/** What every node of one window's tree reads. */
export interface Tree {
  pieces: TreePieces;
  views: () => JSX.Element;
  /** What the Communities view shows (plan SK2-N4); null where a window has none. */
  communities: () => JSX.Element;
  hasFriendsView: boolean;
  /** The conversation title a chat window's `chatTitle` node shows (the
   *  Host's, as the window's title); "" in a window without one. */
  chatTitle: () => string;
  state: TreeState;
  /** Each node's parent, for a control group's pages. */
  parent: Map<string, ShellNode>;
  /** One engine menu's tree (`dto_skin_menu.ts`): the Host's, or built from its flat rows. */
  menus: (menu: EngineMenu) => MenuNode[];
  /** Run one trigger's action for a node: a tree operation here, anything
   *  else through the dispatcher. */
  run: (node: string, action: SkinAction) => void;
  /** Edit requests for the name field (the pack's `EditName`). */
  nameEdits: () => number;
  /** An action's accessible name (a tab names the view its page shows). */
  label: (a: SkinAction) => string;
  /** Each node's Host label and art while the window lays the skin reflowed (ADR 0024). */
  served: () => Map<string, ReflowNode> | undefined;
  /** Reflowed: whether a node is drawn in its own place (a grip), so not inside its container. */
  elsewhere: (id: string) => boolean;
}

export const TreeCtx = createContext<Tree>();

/** A shell's engine menus as trees: the Host's `nodes` (a group
 *  conversation's where the Host's live target is a group), bound to the
 *  window's live values and refusals; else built from its flat rows, the
 *  Status radio showing the status the Host answered. */
export const shellMenus =
  (shell: () => SkinShell) =>
  (menu: EngineMenu): MenuNode[] => {
    const signals = skinSignals();
    const inGroup = signals?.menu?.target?.kind === "group";
    const find = (list: SkinShell["menus"]["menus"] | undefined) =>
      list?.find((m) => m.menu === menu);
    const served = (inGroup ? find(shell().menus.group) : undefined) ?? find(shell().menus.menus);
    if (!served) return [];
    const nodes = menuNodes(menu, served.items, served.nodes, { status: authState.status });
    return bindMenu(nodes, signals?.menu, (c) =>
      signals?.cannot.includes(c) ? signals.disabledReasons[c] : undefined
    );
  };

export function useTree(): Tree {
  const ctx = useContext(TreeCtx);
  if (!ctx) throw new Error("a skin node outside SkinTreeWindow");
  return ctx;
}

/**
 * The Host's accessible name for the engine menu a press opens (s54combat
 * `ShellNode.menuNames`, served on the wrapper and on its press part), or
 * undefined when the press opens no menu.
 */
export function hostMenuName(node: ShellNode, press: SkinAction | undefined): string | undefined {
  return press && (press.kind === "menu" || press.kind === "contextMenu")
    ? node.menuNames?.[press.arg]
    : undefined;
}

/** Name a control from its visible caption before falling back to its action. */
export function buttonName(
  node: ShellNode,
  press: SkinAction | undefined,
  tree: Tree
): string | undefined {
  return (
    hostMenuName(node, press) ??
    node.label?.text ??
    node.name ??
    tree.served()?.get(node.id)?.label ??
    (node.disabledReason !== undefined
      ? node.children?.find((child) => child.label)?.label?.text
      : press && tree.label(press))
  );
}

/**
 * The words the nodes above already show. Reflowed (ADR 0024), a part
 * repeating an ancestor's words (xSLIMFIRE's `*MenuTextT`) draws no second
 * label; the part, and its hit target, stay. Authored, that part is the
 * pack's second ink and is drawn (owner ruling: match, never remove):
 * xSLIMFIRE lays `*MenuTextT` (MenuTextCGT, a lighter blue) over
 * `*MenuText` (MenuTextCG) cropped 6 px short (IndentBottom), a two-tone
 * word. Every served word label is `aria-hidden` (NodeLabelView), so the
 * accessible name stays the title's one served label.
 */
export const LabelsAbove = createContext<readonly string[]>([]);
