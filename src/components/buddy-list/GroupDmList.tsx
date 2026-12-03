import { type Component, createMemo, createSignal, For, Show } from "solid-js";
import {
  handleAcceptGroupDm,
  handleDeclineGroupDm,
  handleLeaveGroupDm,
  handleOpenGroupChat,
} from "../../actions/group-dm.actions";
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";
import { groupDmState } from "../../stores/group-dm.store";
import { callHandler, type Handler, RowMenu } from "../menu/RowMenu";

// The buddy list's group DMs (plan E2.6): invites we have not answered,
// with Accept (reviewed by the Host, TrustChanging) and Decline, then the
// groups we are in, each opening the chat window's group mode.
const GroupDmList: Component = () => {
  const [error, setError] = createSignal<string | null>(null);
  const all = createMemo(() => Object.values(groupDmState.groups));
  const invites = createMemo(() => all().filter((g) => g.pending));
  const groups = createMemo(() =>
    all()
      .filter((g) => !g.pending)
      .sort((a, b) => a.name.localeCompare(b.name))
  );

  async function run(answer: Promise<string | null>): Promise<void> {
    setError(null);
    const err = await answer;
    if (err) setError(err);
  }

  /** A group row's menu (plan item 14 (c)): open its chat, or leave it
   *  (the Host reviews the leave). */
  function groupMenu(groupId: string): MenuNode<Handler>[] {
    const target = { kind: "group" as const, id: groupId };
    return [
      {
        kind: "action",
        id: "groupChat.open",
        label: "Open Chat",
        target,
        run: () => handleOpenGroupChat(groupId),
      },
      { kind: "separator", id: "groupChat.sep.leave" },
      {
        kind: "action",
        id: "groupChat.leave",
        label: "Leave Group",
        danger: true,
        target,
        run: () => void run(handleLeaveGroupDm(groupId)),
      },
    ];
  }

  return (
    <Show when={all().length > 0}>
      <section class="group-dm-section" aria-label="Group chats">
        <div class="pending-header">
          <span>Group Chats</span>
        </div>
        <Show when={error()}>
          <div class="form-error" role="alert">
            {error()}
          </div>
        </Show>
        <For each={invites()}>
          {(invite) => (
            <article class="pending-item" aria-label={`Invite to ${invite.name}`}>
              <div class="pending-info">
                <span class="buddy-name">{invite.name}</span>
                <span class="pending-message">{invite.members.map((m) => m.label).join(", ")}</span>
              </div>
              <button
                type="button"
                class="pending-btn-accept"
                aria-label={`Accept invite to ${invite.name}`}
                onClick={() => void run(handleAcceptGroupDm(invite.groupId))}
              >
                Accept
              </button>
              <button
                type="button"
                class="pending-btn-reject"
                aria-label={`Decline invite to ${invite.name}`}
                onClick={() => void run(handleDeclineGroupDm(invite.groupId))}
              >
                Decline
              </button>
            </article>
          )}
        </For>
        <For each={groups()}>
          {(group) => (
            <RowMenu nodes={groupMenu(group.groupId)} run={callHandler} label={group.name}>
              <button
                type="button"
                class="group-dm-row"
                onDblClick={() => handleOpenGroupChat(group.groupId)}
                onKeyDown={(e) => e.key === "Enter" && handleOpenGroupChat(group.groupId)}
              >
                <span class="buddy-name">{group.name}</span>
                <span class="group-dm-count">{group.members.length}</span>
                {/* The name is the visible text (axe `label-content-name-mismatch`, SC 2.5.3). */}
                <span class="sr-only"> members, group chat</span>
              </button>
            </RowMenu>
          )}
        </For>
      </section>
    </Show>
  );
};

export default GroupDmList;
