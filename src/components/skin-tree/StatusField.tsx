import { DropdownMenu } from "@kobalte/core/dropdown-menu";
import { type Component, createEffect, createSignal, For, type JSX, Show } from "solid-js";
import { handleSetStatusMessage } from "../../actions/auth.actions";
import { authState } from "../../stores/auth.store";
import {
  isNetworkConnected,
  networkLabel,
  routeStatus,
  trackNetworkStatus,
} from "../../stores/network.store";
import { returnFocusToTrigger } from "../../utils/dialog_focus";
import { MENU_FIT } from "../menu/menu_place";
import StatusDot from "../status/StatusDot";
import { handleSelectStatus, statusOptions } from "../status/StatusPicker";

/**
 * N3 (design §3), the pack's `StatusEdit`: type an away message and press
 * Enter to set it. While the node is detached from the network the field
 * says so ("Connecting...", Xfire showed connecting in the status field),
 * which replaces the network banner. While our own route is paused (owner
 * decision 65, plan RV1) or down while the Host retries (plan F9-A,
 * "Unreachable — retrying since 14:52") the field says that instead, in
 * the app layout's status line words and ground, with no dismiss, until the
 * Host lifts it: the pack's status field is the tree's status area. The
 * field is the tree's only way to set an away message, so the input stays
 * (decision 49): a press passes through the line to it, and the line steps
 * aside while the input has focus.
 */
export const StatusText: Component<{ attrs: Record<string, unknown> }> = (props) => {
  trackNetworkStatus();
  const [value, setValue] = createSignal("");
  // The input has focus: the paused line steps aside while the away message
  // is typed (focus events, not :focus-within, which WebKit leaves unmatched
  // while the window lacks system focus).
  const [editing, setEditing] = createSignal(false);
  createEffect(() => setValue(authState.statusMessage ?? ""));
  const shown = (): string =>
    isNetworkConnected()
      ? (statusOptions.find((o) => o.value === authState.status)?.label ?? "")
      : networkLabel();
  // In flow the input's intrinsic width separates the caption from its
  // picker. Leave the default room for editing, a message or a route alert.
  const size = () =>
    editing() || value() || routeStatus() ? undefined : Math.max(1, shown().length);
  return (
    <div {...props.attrs} class="skin-status">
      <Show when={!editing() && routeStatus()}>
        {(status) => (
          <div class="skin-status-paused" role="alert" title={status().detail ?? status().text}>
            <span class="skin-status-paused-text">{status().text}</span>
            <Show when={status().detail}>{(why) => <span class="sr-only">{why()}</span>}</Show>
          </div>
        )}
      </Show>
      <input
        class="skin-status-edit"
        title={routeStatus()?.text}
        aria-label="Status message"
        placeholder={shown()}
        size={size()}
        value={value()}
        onInput={(e) => setValue(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") void handleSetStatusMessage(value());
          else if (e.key === "Escape") setValue(authState.statusMessage ?? "");
        }}
        onFocus={() => setEditing(true)}
        onBlur={() => {
          setEditing(false);
          setValue(authState.statusMessage ?? "");
        }}
      />
    </div>
  );
};

/** N3's `DownArrow`: opens Online/Away/Busy/Appear Offline. */
export const StatusList: Component<{ attrs: Record<string, unknown>; children: JSX.Element }> = (
  props
) => {
  // Closing the list puts focus back on the arrow, its ring a keyboard user's only.
  const back = returnFocusToTrigger();
  return (
    <DropdownMenu placement="bottom-end" {...MENU_FIT}>
      <DropdownMenu.Trigger
        ref={back.trigger}
        class="skin-status-list"
        {...props.attrs}
        aria-label="Status"
      >
        {props.children}
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          class="context-menu menu-panel status-picker-dropdown"
          onCloseAutoFocus={back.onCloseAutoFocus}
        >
          <DropdownMenu.RadioGroup value={authState.status} onChange={handleSelectStatus}>
            <For each={statusOptions}>
              {(option) => (
                <DropdownMenu.RadioItem
                  class="context-menu-item menu-row"
                  value={option.value}
                  closeOnSelect
                >
                  <span class="menu-row-mark" aria-hidden="true">
                    <DropdownMenu.ItemIndicator class="menu-mark menu-mark-radio" />
                  </span>
                  <StatusDot status={option.value} />
                  <span class="status-picker-label">{option.label}</span>
                </DropdownMenu.RadioItem>
              )}
            </For>
          </DropdownMenu.RadioGroup>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu>
  );
};
