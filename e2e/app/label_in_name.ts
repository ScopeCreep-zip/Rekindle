// WCAG 2.5.3 Label in Name, as skins-a11y checks it: a control's accessible
// name contains the words it shows, as whole words, case-insensitively.
// Starting the name with them is the criterion's best practice, reported
// apart; a name that holds them only mid-name still meets the criterion.

import type { Browser } from "webdriverio";

/** Where `words` stand in `name`: at its start, within it, or missing. */
export function labelInName(name: string, words: string): "start" | "within" | "missing" {
  const norm = (s: string): string => s.trim().replace(/\s+/g, " ").toLowerCase();
  const n = norm(name);
  const w = norm(words);
  if (!w) return "start";
  const escaped = w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  // Whole words: no letter or digit right before or after the match.
  const whole = new RegExp(`(?<![\\p{L}\\p{N}])${escaped}(?![\\p{L}\\p{N}])`, "u");
  const at = n.search(whole);
  if (at < 0) return "missing";
  return at === 0 ? "start" : "within";
}

/**
 * The buddy list's labelled controls whose name does not hold the label's
 * words (plan SK14, WCAG 2.5.3 Label in Name: contained, as whole words,
 * any case), or whose tooltip does not repeat them (a pressable node's
 * title, the full words where its box cuts them short). Onyx's Logo, named
 * "Rekindle window menu" and showing "Rekindle", meets the criterion.
 */
export async function labelNames(b: Browser): Promise<string[]> {
  const shown = (await b.execute(() =>
    Array.from(document.querySelectorAll<HTMLElement>(".skin-tree [data-skin-node]")).flatMap(
      (el) => {
        if (!el.matches(".skin-tree-button, .skin-menu")) return [];
        const label = el.querySelector(":scope > .skin-node-label");
        const words = (
          label?.querySelector(".skin-node-label-text, .sr-only")?.textContent ?? ""
        ).trim();
        if (!words) return [];
        return [
          {
            id: el.dataset.skinNode ?? "?",
            name: el.getAttribute("aria-label") ?? "",
            title: el.matches(".skin-tree-button") ? (el.getAttribute("title") ?? "") : null,
            words,
          },
        ];
      }
    )
  )) as { id: string; name: string; title: string | null; words: string }[];
  // Words held only mid-name meet 2.5.3; logged as off its best practice.
  return shown.flatMap(({ id, name, title, words }) => {
    const at = labelInName(name, words);
    if (at === "within")
      console.log(`[a11y] ${id}: named "${name}", "${words}" not first (2.5.3 met)`);
    return [
      ...(at === "missing" ? [`${id} named "${name}", shows "${words}"`] : []),
      ...(title !== null && title !== words ? [`${id} titled "${title}"`] : []),
    ];
  });
}
