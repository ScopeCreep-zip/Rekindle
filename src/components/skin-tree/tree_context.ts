import { createContext, type JSX, useContext } from "solid-js";
import type {
  EngineMenu,
  MenuItem,
  ReflowNode,
  ShellNode,
  SkinAction,
} from "../../ipc/commands/dto_skin_tree";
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
  menus: (menu: EngineMenu) => MenuItem[];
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

export function useTree(): Tree {
  const ctx = useContext(TreeCtx);
  if (!ctx) throw new Error("a skin node outside SkinTreeWindow");
  return ctx;
}
