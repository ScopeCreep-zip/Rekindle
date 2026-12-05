import type { JSX } from "@solidjs/web";
import { type Component, createEffect, createSignal, Show, untrack } from "solid-js";
import { handleSetDisplayName } from "../../actions/auth.actions";
import { authState } from "../../stores/auth.store";

/**
 * N1 (design §3): our display name in the pack's `UserNameField`. It
 * shows the name; the pack's own trigger edits it (`EditName`, the default
 * pack's double-click; plan SK2-A5), Enter saves and Escape cancels.
 * `edit` counts the edit requests: each new one opens the editor.
 */
const NameField: Component<{
  attrs: Record<string, unknown>;
  edit: number;
  children: JSX.Element;
}> = (props) => {
  const [editing, setEditing] = createSignal(false);
  const [value, setValue] = createSignal("");
  createEffect(
    () => props.edit,
    () => {
      // Seed the draft once per edit request so a profile update keeps the draft.
      setValue(untrack(() => authState.displayName) ?? "");
      setEditing(true);
    },
    { defer: true }
  );
  async function commit(): Promise<void> {
    await handleSetDisplayName(value());
    setEditing(false);
  }
  return (
    <div {...props.attrs} class="skin-name">
      {props.children}
      <Show
        when={editing()}
        fallback={
          <h1 class="skin-name-text" title={authState.displayName ?? undefined}>
            {authState.displayName ?? "Unknown"}
          </h1>
        }
      >
        <input
          class="skin-name-edit"
          aria-label="Display name"
          value={value()}
          ref={(el) => queueMicrotask(() => el.select())}
          onInput={(e) => setValue(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") void commit();
            else if (e.key === "Escape") setEditing(false);
          }}
          onBlur={() => void commit()}
        />
      </Show>
    </div>
  );
};

export default NameField;
