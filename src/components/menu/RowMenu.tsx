/**
 * A context menu on one row or node (plan item 14): the trigger, its anchor
 * (at the pointer on the row, else under the row, `menu_place.ts`), the fit
 * that keeps it inside the window, and its items through `MenuEntries`.
 * A buddy, channel, category, member or community row builds its tree
 * around its own handlers (`run` calls them); a pack node's menu runs the
 * Host's actions through the window's dispatcher.
 */
import { ContextMenu } from "@kobalte/core/context-menu";
import type { JSX } from "solid-js";
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";
import { returnFocusToTrigger } from "../../utils/dialog_focus";
import { CONTEXT_LOOK, MenuEntries } from "./MenuEntries";
import { CONTEXT_FIT, contextAnchorFor } from "./menu_place";

/** What an app row's item runs: its own handler. */
export type Handler = () => void;

/** Runs an app row's item. */
export const callHandler = (handler: Handler): void => handler();

export function RowMenu<Run>(props: {
  /** The trigger's attributes (class, handlers, the pack node's attributes). */
  attrs?: Record<string, unknown>;
  nodes: MenuNode<Run>[];
  run: (run: Run) => void;
  /** The menu's own accessible name, where the trigger's names something else. */
  label?: string;
  /** The trigger's element where the row is not a plain box (a message's `article`). */
  as?: "div" | "article";
  onClose?: () => void;
  children: JSX.Element;
}): JSX.Element {
  const anchor = contextAnchorFor();
  const back = returnFocusToTrigger();
  const track = (element: HTMLElement): void => {
    anchor.track(element);
    back.trigger(element);
  };
  const onCloseAutoFocus = (event: Event): void => {
    back.onCloseAutoFocus(event);
    props.onClose?.();
  };
  return (
    <ContextMenu {...CONTEXT_FIT} {...anchor.root}>
      <ContextMenu.Trigger as={props.as ?? "div"} ref={track} {...props.attrs}>
        {props.children}
      </ContextMenu.Trigger>
      <ContextMenu.Portal>
        <ContextMenu.Content
          class="context-menu menu-panel"
          aria-label={props.label}
          onCloseAutoFocus={onCloseAutoFocus}
        >
          <MenuEntries nodes={props.nodes} run={props.run} look={CONTEXT_LOOK} />
        </ContextMenu.Content>
      </ContextMenu.Portal>
    </ContextMenu>
  );
}
