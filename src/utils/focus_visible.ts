/**
 * Focus the app moves itself paints a ring only for a keyboard user (critique
 * T7: a ring at rest on the Profile tab, Help and the status arrow after a
 * window load, a dialog or a menu closing).
 *
 * WebKit's `:focus-visible` heuristic paints script focus unless the last
 * focus came from a click, so focus put back after a pointer press, or on a
 * fresh root, drew the keyboard ring. HTML's `focus({ focusVisible })` states
 * it instead: the ring shows when the user's latest input was a key.
 */

/** HTML `FocusOptions` with its `focusVisible` member (not yet in TS's lib.dom). */
interface FocusVisibleOptions extends FocusOptions {
  focusVisible?: boolean;
}

/** Keys that only modify another (a pointer press with Shift held is still a pointer press). */
const MODIFIERS = new Set(["Shift", "Control", "Alt", "Meta", "AltGraph", "CapsLock"]);

let keyboard = false;

if (typeof document !== "undefined") {
  document.addEventListener(
    "keydown",
    (e) => {
      if (!MODIFIERS.has(e.key)) keyboard = true;
    },
    true
  );
  document.addEventListener(
    "pointerdown",
    () => {
      keyboard = false;
    },
    true
  );
}

/** Whether the user's latest input was a key (not a pointer press). */
export function keyboardLast(): boolean {
  return keyboard;
}

/** Move focus to `el`, painting its ring only when `visible`. */
export function focusAs(el: HTMLElement, visible: boolean): void {
  const options: FocusVisibleOptions = { preventScroll: true, focusVisible: visible };
  el.focus(options);
}
