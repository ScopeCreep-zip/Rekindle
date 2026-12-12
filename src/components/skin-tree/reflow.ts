import type {
  ReflowNode,
  ReflowSection,
  ReflowStacks,
  SkinReflow,
} from "../../ipc/commands/dto_skin_reflow";
import type { Edge, ShellNode } from "../../ipc/commands/dto_skin_tree";
import { pressAction } from "./nodeQueries";

/**
 * The reflowed layout of a skin's window (ADR 0024): the same served tree,
 * its controls placed in flow by the Host's semantic sections instead of
 * the pack's coordinates. What a node is and does stays the tree's; this
 * file only chooses which nodes stand in the flow and what art they draw.
 */

/** The sections in the order the flow lays them; `frame` holds no control. */
const FLOW_SECTIONS: ReflowSection[] = [
  "title",
  "controls",
  "tabs",
  "content",
  "composer",
  "actions",
];

/** Roles that stand in the flow themselves; their children (parts, titles, views) go inside them. */
const FLOW_ROLES = new Set<ShellNode["role"]["kind"]>([
  "button",
  "tab",
  // A view's caption (the Host's title, no press): display text in the flow.
  "viewTitle",
  "knob",
  "windowButton",
  "menuBar",
  "menuTitle",
  "nameField",
  "statusText",
  "statusList",
  "chatTitle",
  "titleBar",
  "tabStrip",
  "views",
  "view",
  "infoView",
  "slot",
  "adArea",
  "buttonBar",
  "buttonRow",
  "talkingState",
  "roomName",
  "consoleLabel",
  "lamp",
  "logo",
  "drag",
]);

function edgeOf(n: ShellNode): Edge | undefined {
  const t = (n.triggers ?? []).find((t) => t.run.kind === "resize");
  return t?.run.kind === "resize" ? t.run.arg : undefined;
}

/** Whether `n` is a control: a flow role, or any node a press acts on. */
function standsInFlow(n: ShellNode): boolean {
  if (FLOW_ROLES.has(n.role.kind)) return true;
  return pressAction(n) !== undefined;
}

function index(nodes: ShellNode[], into = new Map<string, ShellNode>()): Map<string, ShellNode> {
  for (const n of nodes) {
    into.set(n.id, n);
    index(n.children ?? [], into);
  }
  return into;
}

/** One window's flow: each section's top-level items in served order, and its resize grips. */
export interface Flow {
  sections: { section: ReflowSection; nodes: ShellNode[] }[];
  grips: { edge: Edge; node: ShellNode }[];
  /** Nodes drawn in their own place (the grips, the window controls): never again inside their container. */
  elsewhere: Set<string>;
  /** Each node’s presentation as served by the Host. */
  served: Map<string, ReflowNode>;
  /** The kept frame stacks the head sections and actions lie within. */
  stacks?: ReflowStacks;
  tight?: boolean;
  /** The content section's block size in the Host's budget, CSS px. */
  contentMin?: number;
}

/**
 * The flow for `reflow` over `root`: every node the Host places outside the
 * frame that is a control, unless an ancestor already stands in the flow
 * (then it is drawn inside that one, with its owner: parts stay with their
 * button). Every applicable control is kept; none is dropped for fit. The
 * frame's resize edges become the rectangular window's grips.
 */
export function flowOf(
  reflow: SkinReflow,
  root: ShellNode[],
  parent: Map<string, ShellNode>
): Flow {
  const byId = index(root);
  const placed = new Set<string>();
  const served = new Map(reflow.nodes.map((r) => [r.id, r]));
  const inFlow = (n: ShellNode): boolean => {
    const entry = served.get(n.id);
    return (
      entry !== undefined && entry.section !== "frame" && entry.show !== "none" && standsInFlow(n)
    );
  };
  const flowAncestor = (n: ShellNode): ShellNode | undefined => {
    for (let p = parent.get(n.id); p; p = parent.get(p.id)) {
      if (inFlow(p)) return p;
    }
    return undefined;
  };
  // A node stands in the section the Host serves it, wherever the pack
  // nests it: a window control in a MenuBar stands in the title row's
  // controls, and Onyx's tabs, laid along its MenuBar, stand in the tabs
  // row (Linux skc46t: drawn inside the menu bar, they wrapped onto two
  // and three rows of the title beside the menu). Inside a flowing node
  // of its own section it stays there: a part with its button.
  const ownSection = (n: ShellNode, section: ReflowSection): boolean => {
    const a = flowAncestor(n);
    return a === undefined || served.get(a.id)?.section !== section;
  };
  const bySection = new Map<ReflowSection, ShellNode[]>(FLOW_SECTIONS.map((s) => [s, []]));
  const grips: Flow["grips"] = [];
  const moved: string[] = [];
  for (const r of reflow.nodes) {
    const n = byId.get(r.id);
    if (!n || placed.has(n.id)) continue;
    const edge = edgeOf(n);
    if (edge !== undefined) {
      grips.push({ edge, node: n });
      placed.add(n.id);
      continue;
    }
    if (!inFlow(n) || !ownSection(n, r.section)) continue;
    bySection.get(r.section)?.push(n);
    placed.add(n.id);
    if (flowAncestor(n)) moved.push(n.id);
  }
  return {
    sections: FLOW_SECTIONS.map((section) => ({ section, nodes: bySection.get(section) ?? [] })),
    grips,
    elsewhere: new Set([...grips.map((g) => g.node.id), ...moved]),
    served,
    stacks: reflow.stacks,
    tight: reflow.tight,
    contentMin: reflow.budget?.sections.find((s) => s.section === "content")?.height,
  };
}

/** The art states the reflow sheet switches on (`skin-reflow.css`). */
const ART_STATES = [
  "hover",
  "down",
  "selected",
  "disabled",
  "talking",
  "ringing",
  "muted",
] as const;

/** Apply the Host's fixed box and art, when this node is in reflow. */
export function reflowVars(node: ReflowNode | undefined): Record<string, string> | undefined {
  if (!node) return undefined;
  const { art, extent } = node;
  const vars: Record<string, string> = {};
  if (extent) {
    vars["--reflow-item-w"] = `${extent[0]}px`;
    vars["--reflow-item-h"] = `${extent[1]}px`;
  }
  if (!art) return vars;
  const { normal } = art;
  vars["--reflow-art"] = `url("${normal.image}")`;
  vars["--reflow-art-w"] = `${normal.width}px`;
  vars["--reflow-art-h"] = `${normal.height}px`;
  for (const state of ART_STATES) {
    const piece = art.states[state];
    if (piece) vars[`--reflow-art-${state}`] = `url("${piece.image}")`;
  }
  const { refused } = art;
  if (refused) vars["--reflow-art-refused"] = `url("${refused.image}")`;
  return vars;
}
