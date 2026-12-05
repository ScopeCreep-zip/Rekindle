import { commands } from "../../ipc/commands";
import { addToast } from "../../stores/toast.store";
import { errorMessage } from "../../utils/error";

export async function handleAssignRole(
  communityId: string,
  pseudonymKey: string,
  roleId: string
): Promise<void> {
  try {
    await commands.assignRole(communityId, pseudonymKey, roleId);
  } catch (e) {
    console.error("Failed to assign role:", e);
    addToast(errorMessage(e), "error");
  }
}

export async function handleUnassignRole(
  communityId: string,
  pseudonymKey: string,
  roleId: string
): Promise<void> {
  try {
    await commands.unassignRole(communityId, pseudonymKey, roleId);
  } catch (e) {
    console.error("Failed to unassign role:", e);
    addToast(errorMessage(e), "error");
  }
}

export async function handleCreateRole(
  communityId: string,
  name: string,
  color: number,
  permissions: string,
  hoist: boolean,
  mentionable: boolean,
  selfAssignable: boolean
): Promise<string | null> {
  try {
    // The role reaches the store with the Host's `RolesChanged`, which
    // carries what only the Host works out (its tag colours, plan E7.3).
    return await commands.createRole(
      communityId,
      name,
      color,
      permissions,
      hoist,
      mentionable,
      selfAssignable
    );
  } catch (e) {
    console.error("Failed to create role:", e);
    addToast("Failed to create role", "error");
    return null;
  }
}

export async function handleEditRole(
  communityId: string,
  roleId: string,
  name: string | null,
  color: number | null,
  permissions: string | null,
  position: number | null,
  hoist: boolean | null,
  mentionable: boolean | null,
  selfAssignable: boolean | null
): Promise<boolean> {
  try {
    await commands.editRole(
      communityId,
      roleId,
      name,
      color,
      permissions,
      position,
      hoist,
      mentionable,
      selfAssignable
    );
    return true;
  } catch (e) {
    console.error("Failed to edit role:", e);
    addToast(errorMessage(e), "error");
    return false;
  }
}

export async function handleDeleteRole(communityId: string, roleId: string): Promise<boolean> {
  try {
    await commands.deleteRole(communityId, roleId);
    return true;
  } catch (e) {
    console.error("Failed to delete role:", e);
    addToast(errorMessage(e), "error");
    return false;
  }
}

export async function handleSelfAssignRole(communityId: string, roleId: string): Promise<void> {
  try {
    await commands.selfAssignRole(communityId, roleId);
  } catch (e) {
    console.error("Failed to self-assign role:", e);
    addToast("Failed to assign role", "error");
  }
}

export async function handleSelfUnassignRole(communityId: string, roleId: string): Promise<void> {
  try {
    await commands.selfUnassignRole(communityId, roleId);
  } catch (e) {
    console.error("Failed to self-unassign role:", e);
    addToast("Failed to remove role", "error");
  }
}
