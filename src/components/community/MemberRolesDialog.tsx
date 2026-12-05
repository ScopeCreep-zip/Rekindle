import { type Component, createMemo, createSignal, For, Show } from "solid-js";
import { EVERYONE_ROLE_ID, type Member, type Role } from "../../stores/community.store";
import Modal from "../common/Modal";
import RoleTag from "./RoleTag";

interface MemberRolesDialogProps {
  member: Member;
  roles: Role[];
  onClose: () => void;
  opener?: HTMLElement;
  onToggle: (roleId: string, assigned: boolean) => Promise<void>;
}

const MemberRolesDialog: Component<MemberRolesDialogProps> = (props) => {
  const [query, setQuery] = createSignal("");
  const [pending, setPending] = createSignal(false);
  const denied = () => props.member.moderation.manageRoles;
  const roles = createMemo(() => {
    const search = query().trim().toLowerCase();
    return props.roles
      .filter((role) => role.id !== EVERYONE_ROLE_ID && role.name.toLowerCase().includes(search))
      .sort((left, right) => right.position - left.position);
  });

  async function toggle(roleId: string, input: HTMLInputElement): Promise<void> {
    // Display the role the Host has confirmed, including through a cancelled review.
    const assigned = props.member.roleIds.includes(roleId);
    input.checked = assigned;
    if (pending() || denied() !== null) return;
    setPending(true);
    try {
      await props.onToggle(roleId, assigned);
    } finally {
      setPending(false);
    }
  }

  return (
    <Modal
      isOpen
      title={`Roles for ${props.member.displayName}`}
      onClose={props.onClose}
      opener={props.opener}
      size="sm"
    >
      <div class="member-role-editor">
        <label class="form-label">
          Search roles
          <input
            class="form-input"
            type="search"
            value={query()}
            onInput={(event) => setQuery(event.currentTarget.value)}
          />
        </label>
        <Show when={denied()}>{(reason) => <p role="status">{reason()}</p>}</Show>
        <fieldset class="member-role-choices" aria-busy={pending() ? "true" : "false"}>
          <legend class="sr-only">Roles</legend>
          <For each={roles()} fallback={<p role="status">No matching roles</p>}>
            {(role) => (
              <label class="member-role-choice">
                <input
                  type="checkbox"
                  checked={props.member.roleIds.includes(role.id)}
                  disabled={denied() !== null}
                  onChange={(event) => void toggle(role.id, event.currentTarget)}
                />
                <RoleTag name={role.name} color={role.color} tagColours={role.tagColours} />
              </label>
            )}
          </For>
        </fieldset>
      </div>
    </Modal>
  );
};

export default MemberRolesDialog;
