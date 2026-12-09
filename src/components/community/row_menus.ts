// The community window's own-row menus (plan item 14 (c)), built from the
// row's handlers so the tree is plain data: our own member row edits our
// community profile and lists the roles we may assign ourselves, and the
// uncategorized "Channels" header makes a category. Never-hide: an item we
// may not run stays listed with the Host's words.
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";
import type { Handler } from "../menu/RowMenu";

/** Why a window without a category handler offers none. */
const NO_CATEGORY_REFUSAL = "Categories can't be made here.";

/** Our own member row's menu: the profile editor, then the roles cascade
 *  (`memberMenu`'s first node, the Host's verdict as for any member). */
export function selfMemberMenu(
  target: { kind: "member"; communityId: string; pseudonymKey: string },
  editProfile: Handler,
  roles: MenuNode<Handler> | undefined
): MenuNode<Handler>[] {
  return [
    {
      kind: "action",
      id: "member.editProfile",
      label: "Edit Community Profile…",
      target,
      run: editProfile,
    },
    ...(roles ? [{ kind: "separator" as const, id: "member.sep.roles" }, roles] : []),
  ];
}

/** The uncategorized header's menu: a new category, refused with the
 *  Host's reason when we may not manage channels. */
export function uncategorizedMenu(
  onCreateCategory: Handler | undefined,
  manageDenied: string | null
): MenuNode<Handler>[] {
  return [
    {
      kind: "action",
      id: "category.create",
      label: "Create Category…",
      refusal: onCreateCategory ? manageDenied : NO_CATEGORY_REFUSAL,
      run: () => onCreateCategory?.(),
    },
  ];
}
