import { Dialog } from "@kobalte/core/dialog";
import type { JSX } from "@solidjs/web";
import { type Component, createEffect, createSignal, Show, untrack } from "solid-js";
import SkinGlyph from "./SkinGlyph";

interface ModalProps {
  isOpen: boolean;
  title: string;
  onClose: () => void;
  opener?: HTMLElement;
  size?: "sm" | "md" | "lg";
  /**
   * When `false`, the Esc key, the close button, and overlay-click are
   * all suppressed. Use for takeover dialogs where the user must
   * complete an action (e.g., gated-community onboarding). Defaults
   * to `true`.
   */
  dismissable?: boolean;
  children: JSX.Element;
}

/**
 * Architecture §32 a11y — Kobalte Dialog provides WAI-ARIA APG-compliant
 * focus trap, scroll lock, `aria-modal`, return-focus-to-trigger, and
 * dismissable-layer support out of the box. Esc / overlay-click /
 * focus-outside are suppressed when `dismissable={false}`.
 */
const Modal: Component<ModalProps> = (props) => {
  const isDismissable = (): boolean => props.dismissable !== false;

  function handleOpenChange(open: boolean): void {
    if (!open && isDismissable()) {
      props.onClose();
    }
  }

  function suppressIfLocked(event: Event): void {
    if (!isDismissable()) event.preventDefault();
  }

  const [content, setContent] = createSignal<HTMLElement>();
  // Kobalte's focus trap stays active. Move focus with the DOM lifecycle:
  // its automatic focus callbacks wait for paint, which a background
  // WebView can defer even though the dialog is already open or closed.
  const suppressAutoFocus = (event: Event): void => event.preventDefault();
  createEffect(
    () => (props.isOpen ? content() : undefined),
    (dialog) => {
      if (!dialog) return;
      const active = document.activeElement;
      const opener = untrack(() => props.opener) ?? active;
      let open = true;
      queueMicrotask(() => {
        if (open && dialog.isConnected && !dialog.contains(document.activeElement)) {
          dialog.focus({ preventScroll: true });
        }
      });
      return () => {
        open = false;
        queueMicrotask(() => {
          const focused = document.activeElement;
          if (focused !== document.body && !dialog.contains(focused)) return;
          if (opener instanceof HTMLElement && opener.isConnected) {
            opener.focus({ preventScroll: true });
          }
        });
      };
    }
  );

  return (
    <Dialog open={props.isOpen} onOpenChange={handleOpenChange} modal={true}>
      <Dialog.Portal>
        <Dialog.Overlay class="modal-overlay" />
        <div class="modal-overlay-positioner">
          <Dialog.Content
            class={`modal-container modal-container-${props.size ?? "md"}`}
            ref={setContent}
            onOpenAutoFocus={suppressAutoFocus}
            onCloseAutoFocus={suppressAutoFocus}
            onEscapeKeyDown={suppressIfLocked}
            onPointerDownOutside={suppressIfLocked}
            onInteractOutside={suppressIfLocked}
          >
            <div class="modal-header">
              <Dialog.Title class="modal-title">{props.title}</Dialog.Title>
              <Show when={isDismissable()}>
                <Dialog.CloseButton class="modal-close-btn" aria-label="Close dialog">
                  <SkinGlyph name="close" />
                </Dialog.CloseButton>
              </Show>
            </div>
            <div class="modal-body">{props.children}</div>
          </Dialog.Content>
        </div>
      </Dialog.Portal>
    </Dialog>
  );
};

export default Modal;
