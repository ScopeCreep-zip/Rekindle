import type {
  Edge,
  ReflowArt,
  ReflowNode,
  ReflowPieces,
  ReflowSection,
  ShellNode,
  SkinReflow,
} from "../../ipc/commands/dto_skin_tree";
import { pressAction } from "./nodeQueries";

/**
 * The reflowed layout of a skin's window (ADR 0024): the same served tree,
 * its controls placed in flow by the Host's semantic sections instead of
 * the pack's coordinates. What a node is and does stays the tree's; this
 * file only chooses which nodes stand in the flow and what art they draw.
 */

/** The sections in the order the flow lays them; `frame` holds no control. */
const FLOW_SECTIONS: ReflowSection[] = ["title", "tabs", "content", "composer", "actions"];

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
  /** Nodes drawn in their own place (the grips): never again inside their container. */
  elsewhere: Set<string>;
  /**
   * Each served node's art, and the Host's flow label only for a top-level
   * flow item: a nested part or a grip shows no words of its own, so every
   * control is drawn once (its art, or else the Host's label).
   */
  served: Map<string, ReflowNode>;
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
  const inFlow = (n: ShellNode, section: ReflowSection): boolean =>
    section !== "frame" && standsInFlow(n);
  const sectionOf = new Map(reflow.nodes.map((r) => [r.id, r.section]));
  const ancestorInFlow = (n: ShellNode): boolean => {
    for (let p = parent.get(n.id); p; p = parent.get(p.id)) {
      const s = sectionOf.get(p.id);
      if (s !== undefined && inFlow(p, s)) return true;
    }
    return false;
  };
  const bySection = new Map<ReflowSection, ShellNode[]>(FLOW_SECTIONS.map((s) => [s, []]));
  const grips: Flow["grips"] = [];
  for (const r of reflow.nodes) {
    const n = byId.get(r.id);
    if (!n || placed.has(n.id)) continue;
    const edge = edgeOf(n);
    if (edge !== undefined) {
      grips.push({ edge, node: n });
      placed.add(n.id);
      continue;
    }
    if (!inFlow(n, r.section) || ancestorInFlow(n)) continue;
    bySection.get(r.section)?.push(n);
    placed.add(n.id);
  }
  const top = new Set([...bySection.values()].flat().map((n) => n.id));
  return {
    sections: FLOW_SECTIONS.map((section) => ({ section, nodes: bySection.get(section) ?? [] })),
    grips,
    elsewhere: new Set(grips.map((g) => g.node.id)),
    served: new Map(
      reflow.nodes.map((r) => [r.id, top.has(r.id) ? r : { ...r, label: undefined }])
    ),
  };
}

/** A piece set's single drawable piece: its middle, else the first the pack gives. */
function pieceOf(set: ReflowPieces | undefined) {
  if (!set) return undefined;
  return set.middle ?? Object.values(set)[0];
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

/**
 * `art` as the custom properties the reflow sheet draws: each piece at its
 * intrinsic size (`--reflow-art-w/-h`), the normal image and every state
 * image the pack gives, and the refused image. Undefined for a node with
 * no art (it shows its Host label instead).
 */
export function artVars(art: ReflowArt | undefined): Record<string, string> | undefined {
  const normal = pieceOf(art?.normal);
  if (!art || !normal) return undefined;
  const vars: Record<string, string> = {
    "--reflow-art": `url("${normal.image}")`,
    "--reflow-art-w": `${normal.width}px`,
    "--reflow-art-h": `${normal.height}px`,
  };
  for (const state of ART_STATES) {
    const piece = pieceOf(art.states[state]);
    if (piece) vars[`--reflow-art-${state}`] = `url("${piece.image}")`;
  }
  const refused = pieceOf(art.refused);
  if (refused) vars["--reflow-art-refused"] = `url("${refused.image}")`;
  return vars;
}
