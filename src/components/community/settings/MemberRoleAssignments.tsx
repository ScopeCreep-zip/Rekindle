import { type Component, createMemo, createSignal, createUniqueId, For, Show } from "solid-js";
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
  const searchLabel = createUniqueId();
  const [query, setQuery] = createSignal("");
  const [memberKey, setMemberKey] = createSignal(props.initialMember ?? "");
  const [saving, setSaving] = createSignal(false);
  const member = () => props.community.members.find((m) => m.pseudonymKey === memberKey());
  const roles = createMemo(() => {
    const search = query().trim().toLowerCase();
    return props.community.roles
      .filter((role) => role.id !== EVERYONE_ROLE_ID && role.name.toLowerCase().includes(search))
      .sort((a, b) => b.position - a.position);
  });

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
          onChange={(key) => {
            setMemberKey(key);
            setQuery("");
          }}
          options={props.community.members.map((m) => ({
            value: m.pseudonymKey,
            label: m.displayName,
          }))}
        />
      </FormField>
      <Show when={member()}>
        {(selected) => (
          <div class="member-role-editor">
            <FormField label="Search roles" controlId={searchLabel}>
              <input
                id={searchLabel}
                class="form-input"
                type="search"
                value={query()}
                onInput={(event) => setQuery(event.currentTarget.value)}
              />
            </FormField>
            <div class="role-picker-list settings-role-picker" aria-busy={saving()}>
              <For each={roles()} fallback={<p role="status">No matching roles</p>}>
                {(role) => {
                  const has = () => selected().roleIds.includes(role.id);
                  const refusal = () => refusalFor(selected(), role);
                  return (
                    <label
                      class="role-picker-item member-role-choice"
                      classList={{ "role-picker-item-active": has() }}
                    >
                      <input
                        type="checkbox"
                        class="role-picker-checkbox"
                        checked={has()}
                        disabled={refusal() !== null}
                        aria-disabled={saving() || refusal() !== null}
                        title={refusal() ?? selected().moderation.manageRoles ?? undefined}
                        aria-description={
                          refusal() ?? selected().moderation.manageRoles ?? undefined
                        }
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
          </div>
        )}
      </Show>
    </>
  );
};

export default MemberRoleAssignments;
