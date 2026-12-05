import { type Component, For, onCleanup, onSettled } from "solid-js";
import {
  closeShortcutsHelp,
  openShortcutsHelp,
  shortcutsHelpOpen,
  shortcutsHelpOpener,
} from "../../stores/shortcuts_help.store";
import { isHelpChord, keyLabel, SHORTCUT_SECTIONS } from "../../utils/keyboard_shortcuts";
import { createScrollFocus } from "../../utils/scroll_focus";
import Modal from "./Modal";

/**
 * The keyboard-shortcuts help dialog (wiring guide §13f): every shortcut
 * the app has, grouped by where it works. Mounted once per window at the
 * router root; Mod+/ opens it from anywhere in the window, and the buddy
 * list's action bar has a button for it.
 */
const KeyboardShortcutsDialog: Component = () => {
  const scrollFocus = createScrollFocus<HTMLElement>();

  function onKeyDown(e: KeyboardEvent): void {
    if (isHelpChord(e)) {
      e.preventDefault();
      openShortcutsHelp();
    }
  }
  onSettled(() => {
    void (() => window.addEventListener("keydown", onKeyDown))();
  });
  onCleanup(() => window.removeEventListener("keydown", onKeyDown));

  return (
    <Modal
      isOpen={shortcutsHelpOpen()}
      title="Keyboard shortcuts"
      onClose={closeShortcutsHelp}
      opener={shortcutsHelpOpener()}
      size="md"
    >
      {/* The list scrolls on a short window: it is a named, focusable
       * region so the keyboard can scroll it (SC 2.1.1). */}
      <section
        class="shortcuts-help"
        aria-label="All shortcuts"
        ref={scrollFocus.setElement}
        tabindex={scrollFocus.tabIndex()}
      >
        <For each={SHORTCUT_SECTIONS}>
          {(section) => (
            <section class="shortcuts-help-section" aria-label={section.title}>
              <h3 class="shortcuts-help-heading">{section.title}</h3>
              <dl class="shortcuts-help-list">
                <For each={section.rows}>
                  {(row) => (
                    <div class="shortcuts-help-row">
                      <dt class="shortcuts-help-keys">
                        <For each={row.keys}>
                          {(chord, i) => (
                            <>
                              {i() > 0 ? <span class="shortcuts-help-or"> or </span> : null}
                              <kbd class="shortcuts-help-chord">
                                <For each={chord}>
                                  {(key, k) => (
                                    <>
                                      {k() > 0 ? "+" : null}
                                      <kbd class="shortcuts-help-key">{keyLabel(key)}</kbd>
                                    </>
                                  )}
                                </For>
                              </kbd>
                            </>
                          )}
                        </For>
                      </dt>
                      <dd class="shortcuts-help-action">{row.action}</dd>
                    </div>
                  )}
                </For>
              </dl>
            </section>
          )}
        </For>
      </section>
    </Modal>
  );
};

export default KeyboardShortcutsDialog;
