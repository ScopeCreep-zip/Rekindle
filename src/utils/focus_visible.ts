/**
 * Focus the app moves itself paints a ring only for a keyboard user (critique
 * T7: a ring at rest on the Profile tab, Help and the status arrow after a
 * window load, a dialog or a menu closing).
 *
 * WebKit's `:focus-visible` heuristic paints script focus unless the last
 * focus came from a click, so focus put back after a pointer press, or on a
 * fresh root, drew the keyboard ring. HTML's `focus({ focusVisible })` states
 * it instead: the ring shows when the user's latest input was a key.
 *
 * Not every WebKit the app runs on honours that option (WebKit bug 242456
 * landed in 2023, after the WebKitGTK 2.40 floor; Linux #83 still saw rings at
 * rest on Help and the status arrow), so focus put back for a pointer user is
 * also marked `data-focus-quiet`, under which the a11y layer draws no ring
 * (00-focus.css). The mark goes at the user's next key or the element's blur,
 * so a keyboard user always gets the ring (WCAG 2.4.7).
 */

/** The mark of focus the app put back for a pointer user. */
const QUIET = "data-focus-quiet";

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
      if (MODIFIERS.has(e.key)) return;
      keyboard = true;
      for (const el of document.querySelectorAll(`[${QUIET}]`)) el.removeAttribute(QUIET);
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
  if (visible) {
    el.removeAttribute(QUIET);
  } else {
    el.setAttribute(QUIET, "");
    el.addEventListener("blur", () => el.removeAttribute(QUIET), { once: true });
  }
  const options: FocusVisibleOptions = { preventScroll: true, focusVisible: visible };
  el.focus(options);
}
