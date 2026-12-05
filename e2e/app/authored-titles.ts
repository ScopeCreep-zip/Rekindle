import type { ShellNode } from "../../src/ipc/commands/dto_skin_tree.ts";

/** What the window draws of its titles: each drawn title's words, and each menu trigger's name. */
interface Titles {
  menuTitles: string[];
  viewTitles: string[];
  /** Drawn titles whose words are blank or not painted. */
  blank: string[];
  /** Menu triggers with no accessible name. */
  unnamed: string[];
}

/** Runs inside the webview, with the pack's sheet and authored tree laid. */
export function authoredTitles(root: ShellNode[]): Titles {
  const labels = new Map<string, ShellNode["label"]>();
  const collect = (nodes: ShellNode[]): void => {
    for (const node of nodes) {
      labels.set(node.id, node.label);
      collect(node.children ?? []);
    }
  };
  collect(root);
  const shown = (e: Element): boolean =>
    !e.closest("[hidden]") && e.getBoundingClientRect().width > 0;
  // Painted: a box of at least 4 px inside the window, visible, opaque ink.
  const painted = (e: Element): boolean => {
    const r = e.getBoundingClientRect();
    const cs = getComputedStyle(e);
    return (
      r.width >= 4 &&
      r.height >= 4 &&
      r.right > 0 &&
      r.left < innerWidth &&
      r.bottom > 0 &&
      r.top < innerHeight &&
      cs.visibility === "visible" &&
      cs.opacity !== "0" &&
      cs.color !== "rgba(0, 0, 0, 0)"
    );
  };
  const skinImage = (style: CSSStyleDeclaration): boolean =>
    style.backgroundImage.includes("skin://") || style.backgroundImage.includes("skin.localhost/");
  const bitmap = (node: HTMLElement): boolean => {
    const r = node.getBoundingClientRect();
    // A plate may paint its individual menus in one image. Restrict the
    // lookup to the node, a direct art part, or its immediate pack plate.
    const art = [
      node,
      ...node.querySelectorAll(':scope > [data-skin-role="part"]'),
      node.dataset.skinRole === "menuTitle" && node.parentElement?.matches("[data-skin-node]")
        ? node.parentElement
        : null,
    ];
    return art.some((el) => {
      if (!el || !painted(el)) return false;
      const b = el.getBoundingClientRect();
      const width = Math.min(r.right, b.right) - Math.max(r.left, b.left);
      const height = Math.min(r.bottom, b.bottom) - Math.max(r.top, b.top);
      return (
        width >= 4 &&
        height >= 4 &&
        (skinImage(getComputedStyle(el)) || skinImage(getComputedStyle(el, "::after")))
      );
    });
  };
  const words = (sel: string, blank: string[]): string[] =>
    Array.from(document.querySelectorAll<HTMLElement>(sel))
      .filter(shown)
      .flatMap((n) => {
        const id = n.dataset.skinNode ?? "";
        const expected = labels.get(id);
        const text = n.querySelector<HTMLElement>(
          ":scope > .skin-node-label .skin-node-label-text"
        );
        const said = (text?.textContent ?? "").trim();
        if (text && said !== "" && said === expected?.text.trim() && painted(text)) return [said];
        if (!text) {
          const label = n.querySelector(":scope > .skin-node-label");
          if (label) {
            const glyph = label.querySelector("svg");
            const name = label.getAttribute("title")?.trim();
            if (
              name && expected?.glyph && name === expected.text.trim() &&
              glyph?.querySelector("path[d]") && painted(glyph)
            ) {
              return [name];
            }
          } else if (labels.has(id) && !expected && bitmap(n)) {
            return [];
          }
        }
        blank.push(`${n.dataset.skinNode} (${n.dataset.skinRole})`);
        return [];
      });
  const blank: string[] = [];
  const menuTitles = words('.skin-tree [data-skin-role="menuTitle"]', blank);
  const viewTitles = words('.skin-tree [data-skin-role^="viewTitle:"]', blank);
  const unnamed = Array.from(document.querySelectorAll<HTMLElement>(".skin-tree .skin-menu"))
    .filter(shown)
    .filter((t) => !(t.getAttribute("aria-label") ?? "").trim())
    .map((t) => t.dataset.skinNode ?? "?");
  return { menuTitles, viewTitles, blank, unnamed };
}
