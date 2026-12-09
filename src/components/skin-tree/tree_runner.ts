import { handleOpenDocs, openSettingsTab } from "../../actions/app_menu.actions";
import type { ShellRunner } from "../../actions/skin.actions";
import type { SkinAction } from "../../ipc/commands/dto_skin_tree";

/**
 * The runner for the operations the Host hands back that act on a skin
 * tree: `treeOp` applies a tree operation (true when the tree took it);
 * `editName` starts the tree's name edit. Split from SkinTreeWindow.tsx
 * by topic (600-line ceiling).
 */
export function treeRunner(
  treeOp: (node: string, action: SkinAction) => boolean,
  editName: () => void
): ShellRunner {
  return (op, node) => {
    switch (op.kind) {
      case "setState":
      case "showTile":
      case "hideTile":
      case "groupPage":
        // A page is handled once set, views or not (false is for a press).
        return treeOp(node, op as SkinAction) || op.kind === "groupPage";
      case "showView":
        if (treeOp(node, { kind: "showView", arg: op.arg })) return true;
        if (op.arg === "options") {
          openSettingsTab("application");
          return true;
        }
        if (op.arg === "help") {
          handleOpenDocs();
          return true;
        }
        return false;
      case "editName":
        editName();
        return true;
      default:
        return false;
    }
  };
}
