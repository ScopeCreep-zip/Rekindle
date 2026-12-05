import { Popover } from "@kobalte/core/popover";
import {
  type Component,
  createEffect,
  createSignal,
  createTrackedEffect,
  createUniqueId,
  For,
  Show,
  untrack,
} from "solid-js";
import { canSend } from "../../actions/chat.actions";
import { handleUploadAttachment } from "../../actions/community.actions";
import { voiceState } from "../../stores/voice.store";
import SkinGlyph from "../common/SkinGlyph";
import { SlotMount } from "../skin-tree/slots";
import EmojiPicker from "./EmojiPicker";
import type { MessageInputProps } from "./message_input/types";
import { useMentionAutocomplete } from "./message_input/useMentionAutocomplete";
import { useSlowmode } from "./message_input/useSlowmode";
import { useVoiceRecorder } from "./message_input/useVoiceRecorder";
import ReplyPreview from "./ReplyPreview";

const MessageInput: Component<MessageInputProps> = (props) => {
  const [body, setBody] = createSignal("");
  const [showEmojiPicker, setShowEmojiPicker] = createSignal(false);
  const mentionListId = createUniqueId();
  const mentionOptionId = (index: number) => `${mentionListId}-option-${index}`;
  let textareaRef: HTMLTextAreaElement | undefined;

  const mentions = useMentionAutocomplete({
    communityId: () => props.communityId,
    channelId: () => props.peerId,
    body,
    setBody,
    getTextarea: () => textareaRef,
  });
  const mentionOpen = () =>
    mentions.mentionQuery() !== null && mentions.mentionCandidates().length > 0;
  const recorder = useVoiceRecorder({
    communityId: () => props.communityId,
    channelId: () => props.peerId,
  });
  const slowmode = useSlowmode(props);

  // When entering edit mode, populate the input with the message body.
  createTrackedEffect(() => {
    const edit = props.editMode;
    if (edit) setBody(edit.body);
  });

  function getBody(): string {
    return body();
  }

  function clearInput(): void {
    setBody("");
  }

  function onKeyDown(e: KeyboardEvent): void {
    if (slowmode.effectiveDisabled()) return;

    // Mention picker absorbs ArrowUp/Down/Enter/Tab/Escape when open.
    if (mentions.tryConsumeKeyDown(e)) return;

    // Edit mode: Escape cancels, Enter saves.
    if (props.editMode) {
      if (e.key === "Escape") {
        e.preventDefault();
        props.onEditCancel?.();
        clearInput();
        return;
      }
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        const text = getBody().trim();
        if (text && text !== props.editMode.body) {
          props.onEditSave?.(props.editMode.messageId, text);
        } else {
          props.onEditCancel?.();
        }
        clearInput();
        return;
      }
      return;
    }

    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  }

  /** Send the draft as Enter does (the Send button's action). */
  function send(): void {
    if (slowmode.effectiveDisabled()) return;
    const text = getBody();
    if (canSend(text)) {
      props.onSend(props.peerId, text, props.replyTo?.messageId);
      clearInput();
      props.onDismissReply?.();
      slowmode.recordSent();
    }
  }

  function onInput(e: InputEvent): void {
    const target = e.target as HTMLTextAreaElement;
    setBody(target.value);
    // Recompute mention picker query from the new caret position.
    mentions.recomputeOnInput(target.value, target.selectionStart ?? target.value.length);
    props.onTyping?.();
    props.onDraftChanged?.(target.value);
  }

  function insertEmoji(value: string): void {
    setBody((current) => `${current}${value}`);
    setShowEmojiPicker(false);
  }

  async function handleAttachClick(): Promise<void> {
    if (!props.communityId) return;
    await handleUploadAttachment(props.communityId, props.peerId);
  }

  // We may not post here (the Host's reason) or a slowmode cooldown runs:
  // the composer stays, every control disabled with the reason (never-hide).
  const blocked = slowmode.effectiveDisabled;
  const sendDisabled = () => blocked() || !canSend(body());
  const notice = () => (blocked() ? props.disabledNoticeId : undefined);
  const inlineReason = () =>
    blocked() && !notice() ? slowmode.effectiveDisabledMessage() : undefined;

  createEffect(
    () => [blocked(), recorder.recording()] as const,
    ([isBlocked, recording]) => {
      if (!isBlocked) return;
      setShowEmojiPicker(false);
      if (recording) void untrack(() => recorder.stopRecording(false));
    }
  );

  return (
    <div class="message-input-wrapper">
      <Show when={props.editMode}>
        <div class="edit-mode-header">
          <span>Editing message</span>
          <button
            type="button"
            class="edit-mode-cancel"
            onClick={() => {
              props.onEditCancel?.();
              clearInput();
            }}
            title="Cancel edit (Esc)"
            aria-label="Cancel edit"
          >
            <SkinGlyph name="close" />
          </button>
        </div>
      </Show>
      <Show when={!props.editMode}>
        <ReplyPreview replyTo={props.replyTo ?? null} onDismiss={() => props.onDismissReply?.()} />
      </Show>
      <div class="message-input-shell">
        <Show when={props.communityId && !props.editMode}>
          <button
            class="message-input-attach-btn"
            type="button"
            disabled={blocked()}
            aria-disabled={blocked() ? "true" : "false"}
            title={inlineReason() ?? "Attach file"}
            aria-label="Attach file"
            aria-description={inlineReason()}
            aria-describedby={notice()}
            data-disabled-by={notice() ? "shell" : undefined}
            onClick={() => void handleAttachClick()}
          >
            <SkinGlyph name="paperclip" />
          </button>
        </Show>
        <Show when={props.communityId && !props.editMode}>
          <button
            class={`message-input-mic-btn ${recorder.recording() ? "message-input-mic-btn-active" : ""}`}
            type="button"
            title={
              inlineReason() ??
              (recorder.recording()
                ? "Release to send (mousedown to record)"
                : "Hold to record voice")
            }
            aria-label={
              recorder.recording()
                ? "Recording voice — release to send"
                : "Hold to record a voice message"
            }
            aria-pressed={recorder.recording() ? "true" : "false"}
            disabled={blocked()}
            aria-disabled={blocked() ? "true" : "false"}
            aria-description={inlineReason()}
            aria-describedby={notice()}
            data-disabled-by={notice() ? "shell" : undefined}
            onMouseDown={() => void recorder.startRecording()}
            onMouseUp={() => void recorder.stopRecording(true)}
            onMouseLeave={() => recorder.recording() && void recorder.stopRecording(true)}
            onTouchStart={() => void recorder.startRecording()}
            onTouchEnd={() => void recorder.stopRecording(true)}
          >
            <SkinGlyph name={recorder.recording() ? "mic.off" : "mic.on"} />
            <Show when={recorder.recording()}>
              <span class="message-input-mic-timer">
                {Math.floor(recorder.recordedMs() / 1000)}s
              </span>
            </Show>
          </button>
        </Show>
        {/* Plan §Failure 3 — Kobalte Popover with Popover.Portal so the
         * picker isn't clipped by `.message-input-area`'s flex/overflow
         * box. Same pattern as MessageBubble's react picker. */}
        <Popover open={!blocked() && showEmojiPicker()} onOpenChange={setShowEmojiPicker}>
          <Popover.Trigger
            as="button"
            class="message-input-emoji-btn"
            type="button"
            disabled={blocked()}
            aria-disabled={blocked() ? "true" : "false"}
            title={inlineReason() ?? "Insert emoji"}
            aria-label="Insert emoji"
            aria-description={inlineReason()}
            aria-describedby={notice()}
            data-disabled-by={notice() ? "shell" : undefined}
            aria-pressed={!blocked() && showEmojiPicker() ? "true" : "false"}
          >
            <SkinGlyph name="emoticon" />
          </Popover.Trigger>
          <Popover.Portal>
            <Popover.Content class="emoji-picker-popover">
              <EmojiPicker
                communityId={props.communityId}
                mode="message"
                activeVoiceChannelId={
                  voiceState.activeCallType === "community" ? voiceState.channelId : null
                }
                onSelect={insertEmoji}
                onClose={() => setShowEmojiPicker(false)}
              />
            </Popover.Content>
          </Popover.Portal>
        </Popover>
        <textarea
          ref={(el) => (textareaRef = el)}
          class={`message-input message-input-field ${props.editMode ? "message-input-editing" : ""}`}
          placeholder={
            notice()
              ? undefined
              : (inlineReason() ?? (props.editMode ? "Edit your message..." : "Type a message..."))
          }
          disabled={blocked()}
          aria-disabled={blocked() ? "true" : "false"}
          aria-description={inlineReason()}
          aria-describedby={notice()}
          data-disabled-by={notice() ? "shell" : undefined}
          value={props.disabled ? "" : body()}
          onInput={onInput}
          onKeyDown={onKeyDown}
          rows={2}
          aria-label={props.label}
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={mentionOpen() ? "true" : "false"}
          aria-controls={mentionOpen() ? mentionListId : undefined}
          aria-activedescendant={
            mentionOpen() ? mentionOptionId(mentions.mentionSelected()) : undefined
          }
        />
        {/* Xfire's chat window has a Send button (plan E7.7.7, CLAUDE.md
         * "1:1 Xfire look"); Enter still sends. */}
        <Show when={props.sendButton && !props.editMode}>
          <SlotMount slot="chatSend">
            <button
              class="message-input-send-btn"
              type="button"
              disabled={sendDisabled()}
              aria-disabled={sendDisabled() ? "true" : "false"}
              title={inlineReason()}
              aria-label="Send"
              aria-description={inlineReason()}
              aria-describedby={notice()}
              data-disabled-by={notice() ? "shell" : undefined}
              onClick={() => {
                send();
                textareaRef?.focus();
              }}
            >
              <span class="message-input-send-label">Send</span>
            </button>
          </SlotMount>
        </Show>
        {/* Architecture §28.5 — mention autocomplete popover.
         * Implements the ARIA combobox listbox pattern (2026-canon):
         * arrow keys move `mentionSelected`, Enter applies, Esc
         * dismisses; the textarea uses `aria-activedescendant` to
         * name the active option while the textarea retains DOM focus.
         * The options stay outside the sequential focus order. */}
        <Show when={mentionOpen()}>
          <div
            class="mention-popover"
            role="listbox"
            id={mentionListId}
            aria-label="Mention suggestions"
          >
            <For each={mentions.mentionCandidates()}>
              {(candidate, index) => (
                <div
                  role="option"
                  tabindex={-1}
                  id={mentionOptionId(index())}
                  aria-selected={index() === mentions.mentionSelected() ? "true" : "false"}
                  aria-disabled={candidate.deniedReason !== undefined ? "true" : "false"}
                  aria-describedby={
                    candidate.deniedReason !== undefined
                      ? `${mentionOptionId(index())}-reason`
                      : undefined
                  }
                  class={`mention-popover-row ${index() === mentions.mentionSelected() ? "mention-popover-row-active" : ""} ${candidate.deniedReason !== undefined ? "mention-popover-row-denied" : ""}`}
                  onMouseEnter={() => mentions.setMentionSelected(index())}
                  onMouseDown={(e) => {
                    e.preventDefault();
                    mentions.applyMention(candidate);
                  }}
                >
                  <span class={`mention-popover-tag mention-popover-tag-${candidate.kind}`}>
                    {candidate.kind}
                  </span>
                  <span class="mention-popover-label">{candidate.label}</span>
                  <Show when={candidate.deniedReason}>
                    {(reason) => (
                      <span
                        class="mention-popover-reason"
                        id={`${mentionOptionId(index())}-reason`}
                      >
                        {reason()}
                      </span>
                    )}
                  </Show>
                </div>
              )}
            </For>
          </div>
        </Show>
      </div>
    </div>
  );
};

export default MessageInput;
