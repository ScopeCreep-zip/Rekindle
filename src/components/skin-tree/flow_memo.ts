import { type Accessor, createMemo } from "solid-js";
import type { SkinReflow } from "../../ipc/commands/dto_skin_reflow";
import type { ShellNode } from "../../ipc/commands/dto_skin_tree";
import { type Flow, flowOf } from "./reflow";

type Mode = "authored" | "reflowed";

/**
 * Whether two flows lay the same nodes the same way. The nodes are compared
 * by identity (a re-served tree is a new tree), the Host's presentation by
 * value.
 */
function sameFlow(a: Flow | undefined, b: Flow | undefined): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  const sameList = <T>(x: readonly T[], y: readonly T[], eq: (p: T, q: T) => boolean): boolean =>
    x.length === y.length && x.every((v, i) => eq(v, y[i] as T));
  const json = (v: unknown): string => JSON.stringify(v) ?? "";
  return (
    sameList(
      a.sections,
      b.sections,
      (p, q) => p.section === q.section && sameList(p.nodes, q.nodes, (m, n) => m === n)
    ) &&
    sameList(a.grips, b.grips, (p, q) => p.edge === q.edge && p.node === q.node) &&
    a.elsewhere.size === b.elsewhere.size &&
    [...a.elsewhere].every((id) => b.elsewhere.has(id)) &&
    a.served.size === b.served.size &&
    [...a.served].every(([id, r]) => json(r) === json(b.served.get(id))) &&
    json(a.stacks) === json(b.stacks) &&
    a.tight === b.tight &&
    a.contentMin === b.contentMin
  );
}

/**
 * A window's reflowed flow, while it lays reflowed. It changes only when
 * the flow does: a re-lay at the same mode (a newer geometry snapshot, a
 * viewport resize) or a re-served but equal reflow keeps the laid tree, so
 * no section is rebuilt, no slot target replaced, and the composer is never
 * moved out of its focus (defect 157: a re-lay as a post arrived blurred
 * the textarea the user was typing in).
 */
export function createFlow(
  mode: Accessor<Mode>,
  reflow: Accessor<SkinReflow | undefined>,
  root: Accessor<ShellNode[]>,
  parent: Accessor<Map<string, ShellNode>>
): Accessor<Flow | undefined> {
  const reflowed = createMemo(() => mode() === "reflowed");
  return createMemo(
    () => {
      const served = reflow();
      return reflowed() && served ? flowOf(served, root(), parent()) : undefined;
    },
    undefined,
    { equals: sameFlow }
  );
}
