import { createSignal } from "solid-js";

/** Whether this window's keyboard-shortcuts dialog is open (§13f). */
const [shortcutsHelpOpen, setShortcutsHelpOpen] = createSignal(false);
const [shortcutsHelpOpener, setShortcutsHelpOpener] = createSignal<HTMLElement>();

export function openShortcutsHelp(opener?: HTMLElement): void {
  if (shortcutsHelpOpen()) return;
  setShortcutsHelpOpener(opener);
  setShortcutsHelpOpen(true);
}

export function closeShortcutsHelp(): void {
  setShortcutsHelpOpen(false);
  setShortcutsHelpOpener(undefined);
}

export { shortcutsHelpOpen, shortcutsHelpOpener };
