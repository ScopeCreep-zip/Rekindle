import type { Component } from "solid-js";
import { commands } from "../../ipc/commands";
import { friendsState, setFriendsState } from "../../stores/friends.store";
import SimpleInputModal from "../common/SimpleInputModal";

const NewChatModal: Component = () => {
  function handleClose(): void {
    setFriendsState((draft) => {
      draft.showNewChat = false;
    });
  }

  return (
    <SimpleInputModal
      isOpen={friendsState.showNewChat}
      title="New Chat"
      onClose={handleClose}
      onSubmit={(key) => commands.openChatWindow(key)}
      placeholder="Enter public key..."
      submitLabel="Start Chat"
    />
  );
};

export default NewChatModal;
