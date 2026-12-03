/**
 * The menus' keyboard model where it is ours (plan item 14; WAI-ARIA APG
 * menu and menubar patterns). Kobalte moves focus between items (Up/Down,
 * Home/End, typeahead), opens a cascade from its item (Enter, Space, the
 * arrow toward it) and moves between menu bar titles. Two rules it does not
 * keep are kept here:
 *
 * - Escape, and the arrow back toward the opener, close only the cascade
 *   that has focus and return focus to the item that opened it (Kobalte's
 *   Escape closes every open menu, and its Left in a menu bar's cascade
 *   moves to the previous title);
 * - choosing a radio option closes the menu, as Xfire's status and
 *   notification choices did, while a checkbox stays open so several
 *   independent states can be set in one visit.
 */
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";

/** What a key pressed inside an open cascade does. */
export type CascadeKey = "close" | "pass";

export function cascadeKey(key: string, rtl = false): CascadeKey {
  if (key === "Escape") return "close";
  if (key === (rtl ? "ArrowRight" : "ArrowLeft")) return "close";
  return "pass";
}

/** Whether choosing this item closes its menu. */
export function closesOnSelect(kind: MenuNode<unknown>["kind"]): boolean {
  return kind !== "checkbox";
}
