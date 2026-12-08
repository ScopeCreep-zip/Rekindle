import { type Component, createSignal, createUniqueId, For, Show } from "solid-js";
import { handleAssignRole, handleUnassignRole } from "../../../actions/community.actions";
import {
  type Community,
  EVERYONE_ROLE_ID,
  type Member,
  type Role,
} from "../../../stores/community.store";
import FormField from "../../common/FormField";
import SettingsSelect from "../../common/SettingsSelect";

interface Props {
  community: Community;
  initialMember: string | null;
}

const MemberRoleAssignments: Component<Props> = (props) => {
  const label = createUniqueId();
  const [memberKey, setMemberKey] = createSignal(props.initialMember ?? "");
  const [saving, setSaving] = createSignal(false);
  const member = () => props.community.members.find((m) => m.pseudonymKey === memberKey());
  const roles = () =>
    props.community.roles
      .filter((r) => r.id !== EVERYONE_ROLE_ID)
      .sort((a, b) => b.position - a.position);

  // The Host projects a verdict for every role except @everyone, unless the
  // whole menu is refused (yourself, a join not finished): then roleChanges
  // is empty and manageRoles carries the reason.
  const refusalFor = (member: Member, role: Role): string | null => {
    const change = member.moderation.roleChanges.find((c) => c.roleId === role.id);
    return change ? change.denied : member.moderation.manageRoles;
  };

  async function toggle(member: Member, role: Role): Promise<void> {
    if (saving() || refusalFor(member, role) !== null) return;
    const change = member.roleIds.includes(role.id) ? handleUnassignRole : handleAssignRole;
    setSaving(true);
    try {
      await change(props.community.id, member.pseudonymKey, role.id);
    } finally {
      setSaving(false);
    }
  }

  return (
    <>
      <FormField label="Member roles" labelId={label}>
        <SettingsSelect
          labelledBy={label}
          value={memberKey()}
          onChange={setMemberKey}
          options={props.community.members.map((m) => ({
            value: m.pseudonymKey,
            label: m.displayName,
          }))}
        />
      </FormField>
      <Show when={member()}>
        {(selected) => (
          <div class="role-picker-list settings-role-picker">
            <For each={roles()}>
              {(role) => {
                const has = () => selected().roleIds.includes(role.id);
                const refusal = () => refusalFor(selected(), role);
                return (
                  <label class={`role-picker-item ${has() ? "role-picker-item-active" : ""}`}>
                    <input
                      type="checkbox"
                      class="role-picker-checkbox"
                      checked={has()}
                      disabled={refusal() !== null}
                      aria-disabled={saving() || refusal() !== null}
                      title={refusal() ?? selected().moderation.manageRoles ?? undefined}
                      aria-description={refusal() ?? selected().moderation.manageRoles ?? undefined}
                      onClick={(event) => {
                        event.preventDefault();
                        void toggle(selected(), role);
                      }}
                    />
                    {role.name}
                    <Show when={refusal()}>
                      {(reason) => <span class="settings-hint-inline"> — {reason()}</span>}
                    </Show>
                  </label>
                );
              }}
            </For>
          </div>
        )}
      </Show>
    </>
  );
};

export default MemberRoleAssignments;
