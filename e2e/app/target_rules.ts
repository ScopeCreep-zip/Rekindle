// The target rule the Host serves each skin node (plan SK7
// `NodeTarget.rule`), as skins-a11y splits axe's undersized targets.

/** A served shell node, with only what the split reads. */
interface RuleNode {
  id: string;
  target?: { rule: string };
  children?: RuleNode[];
}

/** A served shell: its window, its popup (if it is one) and its tree. */
export interface RuleShell {
  window: string;
  popup?: { name: string };
  root: RuleNode[];
}

/** The document's frame: `data-skin-frame` and, in a popup, `data-skin-popup`. */
export interface RuleFrame {
  kind?: string;
  popup?: string;
}

/**
 * Each node's served target rule in the shell this document lays. Node ids
 * repeat across a pack's windows (Onyx's Main and Chat both hold a
 * Maximize, served short in one and 24 px in the other), so only that
 * shell decides; another window's node of the same id never does.
 */
export function targetRules(shells: RuleShell[], frame: RuleFrame): Map<string, string> {
  const rules = new Map<string, string>();
  const walk = (n: RuleNode): void => {
    if (n.target) rules.set(n.id, n.target.rule);
    for (const c of n.children ?? []) walk(c);
  };
  for (const shell of shells) {
    const own = frame.popup
      ? shell.popup?.name === frame.popup
      : shell.window === frame.kind && !shell.popup;
    if (own) shell.root.forEach(walk);
  }
  return rules;
}

/**
 * Axe's undersized targets (`selectors`, each one's skin node id in `ids`)
 * split by rule: `short` nodes by id, the rest by id or selector. A control
 * meeting 2.5.8 at its press box (`met`) is no finding, served short or not.
 */
export function splitTargets(
  selectors: string[],
  ids: (string | null)[],
  met: string[],
  rules: Map<string, string>
): { short: string[]; other: string[] } {
  const short: string[] = [];
  const other: string[] = [];
  selectors.forEach((sel, i) => {
    if (met.includes(sel)) return;
    const id = ids[i];
    if (id && rules.get(id) === "short") short.push(id);
    else other.push(id ?? sel);
  });
  return { short: short.sort(), other: other.sort() };
}
