import { focusAs, keyboardLast } from "./focus_visible";

/**
 * Focus return for modal dialogs (wiring guide §13c: "on Esc or close,
 * return focus to the element that opened it").
 *
 * Kobalte's modal `Dialog.Content` traps focus, but on close it focuses
 * only its `Dialog.Trigger`. Our dialogs open from state (a button, a menu
 * item, a backend event), not from a Trigger, so focus fell to `<body>`.
 * These handlers record what had focus when the dialog opened (Kobalte
 * calls `onOpenAutoFocus` before it moves focus in) and put it back on
 * close, if that element is still in the document.
 *
 * Spread the result onto `Dialog.Content`. `onOpen` runs after the opener
 * is recorded, for a dialog that picks its own first focus.
 */
export function returnFocusToOpener(onOpen?: (e: Event) => void): {
  onOpenAutoFocus: (e: Event) => void;
  onCloseAutoFocus: (e: Event) => void;
} {
  let opener: HTMLElement | null = null;
  return {
    onOpenAutoFocus: (e: Event) => {
      const active = document.activeElement;
      opener = active instanceof HTMLElement && active !== document.body ? active : null;
      onOpen?.(e);
    },
    onCloseAutoFocus: (e: Event) => {
      const target = opener;
      opener = null;
      if (target?.isConnected) {
        e.preventDefault();
        focusAs(target, keyboardLast());
      }
    },
  };
}

/**
 * Focus return for a Kobalte menu (`DropdownMenu`, `Menubar`, `ContextMenu`):
 * on close the menu puts focus back on its trigger, a ring only for a
 * keyboard user (focus_visible.ts). Pass `trigger` as the trigger's `ref`
 * and spread `onCloseAutoFocus` onto the menu's `Content`.
 */
export function returnFocusToTrigger(): {
  trigger: (el: HTMLElement) => void;
  onCloseAutoFocus: (e: Event) => void;
} {
  let el: HTMLElement | undefined;
  return {
    trigger: (t) => {
      el = t;
    },
    onCloseAutoFocus: (e: Event) => {
      if (!el?.isConnected) return;
      // Kobalte cancels restoration when another control already has focus.
      // Moving it back would close the menu the user just moved to.
      if (e.defaultPrevented && document.activeElement !== el) return;
      e.preventDefault();
      focusAs(el, keyboardLast());
    },
  };
}
