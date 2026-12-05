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
 * Pass both callbacks directly to `Dialog.Content`. `onOpen` runs after the
 * opener is recorded, for a dialog that picks its own first focus.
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
        target.focus({ preventScroll: true });
      }
    },
  };
}

/** Move focus as a mounted dialog opens and closes, even when paint is deferred. */
export function focusMountedDialog(dialog: HTMLElement, opener?: HTMLElement): () => void {
  const doc = dialog.ownerDocument;
  const candidate = opener ?? doc.activeElement;
  const element = doc.defaultView?.HTMLElement;
  const target = element && candidate instanceof element ? candidate : undefined;
  let open = true;
  queueMicrotask(() => {
    if (open && dialog.isConnected && !dialog.contains(doc.activeElement)) {
      dialog.focus({ preventScroll: true });
    }
  });
  return () => {
    open = false;
    queueMicrotask(() => {
      const focused = doc.activeElement;
      if (target?.isConnected && (focused === doc.body || dialog.contains(focused))) {
        target.focus({ preventScroll: true });
      }
    });
  };
}
