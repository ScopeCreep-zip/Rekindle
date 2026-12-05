import { render } from "@solidjs/web";
import NameField from "../../../src/components/skin-tree/NameField";
import SkinTreeWindow from "../../../src/components/skin-tree/SkinTreeWindow";
import { commitLayout, skinLayoutMode } from "../../../src/hooks/skin_layout";
import type { SkinLayoutSnapshot, SkinShell } from "../../../src/ipc/commands/dto_skin_tree";

/** @public Called by the jsdom harness with served DTOs and no native calls. */
export function mountGeometry(root: HTMLElement, shell: SkinShell) {
  const dispose = render(
    () => (
      <div
        class="app-frame"
        data-skin-layout={skinLayoutMode()}
        data-skin-window={skinLayoutMode() === "authored" ? shell.window : undefined}
      >
        <SkinTreeWindow
          shell={shell}
          views={() => null}
          communities={() => null}
          pieces={{ nameField: NameField }}
          chatTitle={() => "A long conversation title"}
        />
      </div>
    ),
    root
  );
  return {
    dispose,
    commit: (snapshot: SkinLayoutSnapshot | null) =>
      commitLayout(snapshot?.key.skinContentKey ?? "", snapshot),
  };
}
