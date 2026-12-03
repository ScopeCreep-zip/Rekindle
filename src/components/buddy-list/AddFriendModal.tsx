import { type Component, createEffect, createSignal, Show } from "solid-js";
import { handleLoadOutgoingInvites } from "../../actions/buddy.actions";
import { friendsState, setFriendsState } from "../../stores/friends.store";
import Modal from "../common/Modal";
import InviteLinkTab from "./InviteLinkTab";
import PublicKeyTab from "./PublicKeyTab";

type Tab = "invite" | "key";

const AddFriendModal: Component = () => {
  const [tab, setTab] = createSignal<Tab>("invite");

  createEffect(
    () => friendsState.showAddFriend,
    (isOpen) => {
      if (isOpen && tab() === "invite") {
        handleLoadOutgoingInvites();
      }
    }
  );

  createEffect(tab, (currentTab) => {
    if (friendsState.showAddFriend && currentTab === "invite") {
      handleLoadOutgoingInvites();
    }
  });

  function handleClose(): void {
    setFriendsState((draft) => {
      draft.showAddFriend = false;
    });
  }

  return (
    <Modal isOpen={friendsState.showAddFriend} title="Add Friend" onClose={handleClose}>
      <div class="form-tabs-equal">
        <button
          type="button"
          class={["form-tab", { active: tab() === "invite" }]}
          onClick={() => setTab("invite")}
        >
          Invite Link
        </button>
        <button
          type="button"
          class={["form-tab", { active: tab() === "key" }]}
          onClick={() => setTab("key")}
        >
          Public Key
        </button>
      </div>

      <Show when={tab() === "invite"}>
        <InviteLinkTab onClose={handleClose} />
      </Show>
      <Show when={tab() === "key"}>
        <PublicKeyTab onClose={handleClose} />
      </Show>
    </Modal>
  );
};

export default AddFriendModal;
