// The Host's compact layout for a framed window (ADR 0024), mirrored by hand
// from Rust's `rekindle_types::dto::skin_reflow`.
import type { NodeGlyph, ViewKey } from "./dto_skin_tree";

export type ReflowSection =
  | "title"
  | "controls"
  | "tabs"
  | "content"
  | "composer"
  | "actions"
  | "frame";
type ReflowRegionState =
  | "normal"
  | "hover"
  | "down"
  | "disabled"
  | "focused"
  | "windowInactive"
  | "selected"
  | "ringing"
  | "talking"
  | "muted";

interface ReflowPiece {
  image: string;
  width: number;
  height: number;
}

interface ReflowArt {
  normal: ReflowPiece;
  states: Partial<Record<ReflowRegionState, ReflowPiece>>;
  refused?: ReflowPiece;
}

export interface ReflowNode {
  id: string;
  section: ReflowSection;
  show: "text" | "icon" | "mount" | "group" | "cover" | "none";
  label?: string;
  art?: ReflowArt;
  /** The Host's sign for an Icon whose pack art is no compact icon. */
  glyph?: NodeGlyph;
  extent?: [number, number];
}

export interface SkinReflow {
  nodes: ReflowNode[];
  /** The flow's block sizes at the window's floor width (`reflow_rows`). */
  budget?: ReflowBudget;
  /** How far the pack's kept frame rows reach into the window (`reflow_frame`). */
  stacks?: ReflowStacks;
  /** The Host uses tighter role dimensions and keeps the frame edge trim. */
  tight?: boolean;
}

/**
 * The kept frame stacks' reach, window CSS px: the head stack's bottom from
 * the window's top edge, the foot stack's top from its bottom edge.
 */
export interface ReflowStacks {
  head: number;
  foot: number;
}

interface ReflowBudget {
  width: number;
  height: number;
  sections: { section: ReflowSection; height: number }[];
  view?: ViewKey;
}
