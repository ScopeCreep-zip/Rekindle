import { type Component, type JSX, onCleanup, onMount } from "solid-js";
import { fitChatTitle } from "./chat_area";

const ChatTitle: Component<{
  attrs: Record<string, unknown>;
  title: string;
  children: JSX.Element;
}> = (props) => {
  let element: HTMLDivElement | undefined;
  onMount(() => {
    if (element) onCleanup(fitChatTitle(element));
  });
  return (
    <div {...props.attrs} title={props.title} ref={element}>
      {props.children}
      <span class="skin-chat-title">{props.title}</span>
    </div>
  );
};

export default ChatTitle;
