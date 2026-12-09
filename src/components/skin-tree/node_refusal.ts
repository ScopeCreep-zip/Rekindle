// Why a skin node is refused, and the Disabled art that says so (plan CR1).

import { createMemo } from "solid-js";
import type { ShellNode, SkinAction } from "../../ipc/commands/dto_skin_tree";
import { skinSignals } from "../../stores/skin-signals.store";
import { isPointer } from "./nodeQueries";
import type { TreeState } from "./signalEffects";
import type { Tree } from "./tree_context";

export function communityActionRefusal(
  action: SkinAction,
  leftReason?: () => string | undefined
): string | undefined {
  const refusal = skinSignals()?.communityActionRefusal;
  return refusal?.actions.some((blocked) => blocked.kind === action.kind)
    ? (leftReason?.() ?? refusal.reason)
    : undefined;
}

export interface NodeRefusal {
  /** Not pressable: the Host refused it, or a signal drew its Disabled art. */
  disabled: () => boolean;
  /** The Host's words for why. */
  reason: () => string | undefined;
  /** The art state the node draws (`data-state`). */
  state: () => string | undefined;
  /** Why it draws its Disabled art (`data-state-cause`). */
  cause: () => string | undefined;
}

/**
 * A node is refused by the Host's own `disabledReason`, by a refused action
 * on one of its pointer triggers (membership ended), or by a signal's
 * Disabled art. The pack's unfocused-window look draws the same art
 * (`windowInactive`) on a node that stays pressable (lead ruling): an
 * inactive window's caption buttons still work.
 */
export function nodeRefusal(
  tree: Tree,
  n: () => ShellNode,
  fx: () => TreeState["nodes"][string] | undefined
): NodeRefusal {
  const actionRefusal = createMemo(() => {
    for (const trigger of n().triggers ?? []) {
      if (!isPointer(trigger.on)) continue;
      const reason = tree.actionRefusal(trigger.run);
      if (reason) return reason;
    }
    return undefined;
  });
  const hostRefused = (): boolean =>
    n().disabledReason !== undefined || actionRefusal() !== undefined;
  return {
    disabled: () =>
      hostRefused() || (fx()?.state === "disabled" && fx()?.cause !== "windowInactive"),
    reason: () => {
      const cause = fx()?.cause;
      return (
        n().disabledReason ??
        actionRefusal() ??
        (cause && cause !== "windowInactive" ? skinSignals()?.disabledReasons[cause] : undefined)
      );
    },
    state: () => (hostRefused() ? "disabled" : fx()?.state),
    cause: () => {
      if (actionRefusal()) return "communityMembership";
      return n().disabledReason === undefined && fx()?.state === "disabled"
        ? fx()?.cause
        : undefined;
    },
  };
}
