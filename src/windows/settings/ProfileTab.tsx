import { type Component, createResource, createSignal, For, Show } from "solid-js";
import { handleSetAvatar } from "../../actions/settings.actions";
import Avatar from "../../components/common/Avatar";
import FormField from "../../components/common/FormField";
import GameIcon from "../../components/game/GameIcon";
import { useDraft } from "../../hooks/useDraft";
import { fetchAvatarUrl } from "../../ipc/avatar";
import { commands } from "../../ipc/commands";
import { authState, setAuthState } from "../../stores/auth.store";
import { addToast } from "../../stores/toast.store";
import { errorMessage } from "../../utils/error";
import { formatDuration } from "../../utils/formatting";
import { formatRelativeTime } from "../../utils/time";

/// The Host's cap (`rekindle_types::presence::limits::MAX_BIO_LEN`,
/// Discord's About Me); the Host refuses a longer one.
const MAX_BIO_LEN = 190;

const ProfileTab: Component = () => {
  // The name shows the hydrated identity until the user edits it; the
  // window's first `hydrateState` resolves after the tab mounts, so a
  // store that fills in late must never overwrite what they typed (walk
  // row ST3: the typed name was replaced by the old one before Enter).
  const name = useDraft(() => authState.displayName ?? "");
  const status = useDraft(() => authState.statusMessage ?? "");
  const [saving, setSaving] = createSignal(false);

  // Our time in each detected game and when we last played it (plan E7.2),
  // from the Host's `game_sessions`.
  const [gameTotals] = createResource(() => commands.getGameTotals());

  // Our bio (plan E7.2), from `identity.bio`; it reaches friends only as a
  // sealed message, never the profile record.
  // The same rule as the name: `getBio` may answer after the user began.
  const [storedBio, { mutate: setStoredBio }] = createResource(() => commands.getBio());
  const bio = useDraft(() => storedBio() ?? "");
  // Characters as the Host counts them (Unicode scalar values).
  const bioLength = () => [...bio.value()].length;

  async function handleSaveBio(typed: string): Promise<void> {
    try {
      setStoredBio(await commands.setBio(typed));
      if (bio.value() === typed) bio.settle();
    } catch (e) {
      console.error("Failed to set bio:", e);
    }
  }

  async function handleSaveName(typed: string): Promise<void> {
    const next = typed.trim();
    if (!next || next === authState.displayName) return;
    try {
      const saved = await commands.setNickname(next);
      setAuthState("displayName", saved);
      if (name.value() === typed) name.settle();
    } catch (e) {
      addToast(`Name not changed: ${errorMessage(e)}`, "error");
    }
  }

  async function handleSaveStatusMessage(typed: string): Promise<void> {
    if (typed.trim() === (authState.statusMessage ?? "")) return;
    try {
      const saved = await commands.setStatusMessage(typed.trim());
      setAuthState("statusMessage", saved.statusMessage || null);
      if (status.value() === typed) status.settle();
    } catch (e) {
      console.error("Failed to set status message:", e);
    }
  }

  const nameEdited = (): boolean => {
    const next = name.value().trim();
    return next !== "" && next !== authState.displayName;
  };
  const statusEdited = (): boolean => status.value().trim() !== (authState.statusMessage ?? "");
  const bioEdited = (): boolean => bio.value() !== (storedBio() ?? "");
  const anyEdited = (): boolean => nameEdited() || statusEdited() || bioEdited();

  async function save(action: () => Promise<void>): Promise<void> {
    if (saving()) return;
    setSaving(true);
    try {
      await action();
    } finally {
      setSaving(false);
    }
  }

  async function handleSaveAll(): Promise<void> {
    const nextName = nameEdited() ? name.value() : undefined;
    const nextStatus = statusEdited() ? status.value() : undefined;
    const nextBio = bioEdited() ? bio.value() : undefined;
    // Each command can open its own Host review. Keep those reviews in
    // order and save the values the user submitted with this press.
    await save(async () => {
      if (nextName !== undefined) await handleSaveName(nextName);
      if (nextStatus !== undefined) await handleSaveStatusMessage(nextStatus);
      if (nextBio !== undefined) await handleSaveBio(nextBio);
    });
  }

  async function handleAvatarUpload(): Promise<void> {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/png, image/jpeg, image/gif";
    input.style.display = "none";
    document.body.appendChild(input);
    input.onchange = async () => {
      const file = input.files?.[0];
      document.body.removeChild(input);
      if (!file) return;
      const arrayBuffer = await file.arrayBuffer();
      const bytes = Array.from(new Uint8Array(arrayBuffer));
      // The picker's MIME type declares the kind; the Host decodes it as
      // that kind only. An unsupported file is shown, not uploaded.
      const set = await handleSetAvatar(bytes, file.type);
      // Refresh avatar in store after upload
      if (set && authState.publicKey) {
        const avatarUrl = await fetchAvatarUrl(authState.publicKey);
        setAuthState("avatarUrl", avatarUrl);
      }
    };
    input.click();
  }

  return (
    <>
      <div class="settings-section-title">Avatar</div>
      <div class="avatar-upload-section">
        <Avatar
          displayName={authState.displayName ?? "?"}
          size={64}
          avatarUrl={authState.avatarUrl ?? undefined}
        />
        <button type="button" class="avatar-upload-btn" onClick={handleAvatarUpload}>
          Change Avatar
        </button>
        <span class="avatar-upload-hint">PNG, JPEG, or GIF (max 256KB)</span>
      </div>
      <div class="settings-section-title">Display Name</div>
      <FormField>
        <div class="form-field-row">
          <input
            class="form-input"
            type="text"
            aria-label="Display name"
            value={name.value()}
            onInput={(e: InputEvent) => name.edit((e.target as HTMLInputElement).value)}
            onKeyDown={(e) => {
              const typed = e.currentTarget.value;
              if (e.key === "Enter") void save(() => handleSaveName(typed));
            }}
          />
        </div>
      </FormField>
      <div class="settings-section-title">Status Message</div>
      <FormField>
        <div class="form-field-row">
          <input
            class="form-input"
            type="text"
            aria-label="Status message"
            placeholder="What's on your mind?"
            value={status.value()}
            onInput={(e: InputEvent) => status.edit((e.target as HTMLInputElement).value)}
            onKeyDown={(e) => {
              const typed = e.currentTarget.value;
              if (e.key === "Enter") void save(() => handleSaveStatusMessage(typed));
            }}
          />
        </div>
      </FormField>
      <div class="settings-section-title">Bio</div>
      <FormField>
        <textarea
          class="form-textarea"
          aria-label="Bio"
          aria-describedby="bio-count"
          rows={3}
          placeholder="Tell your friends about yourself"
          value={bio.value()}
          onInput={(e: InputEvent) => bio.edit((e.target as HTMLTextAreaElement).value)}
        />
        <div class="form-field-row">
          <span
            id="bio-count"
            class="bio-count"
            classList={{ "bio-count-over": bioLength() > MAX_BIO_LEN }}
          >
            {bioLength()} of {MAX_BIO_LEN} characters
          </span>
        </div>
      </FormField>
      {/* One Save for the name, status message and bio edited above. */}
      <div class="settings-button-row">
        <button
          type="button"
          class="form-btn-primary"
          disabled={saving() || !anyEdited() || bioLength() > MAX_BIO_LEN}
          onClick={handleSaveAll}
        >
          Save
        </button>
      </div>
      <div class="settings-section-title">Game Time</div>
      <Show
        when={(gameTotals() ?? []).length > 0}
        fallback={
          <div class="game-time-empty">
            {gameTotals.error ? "Game time could not be read" : "No games played yet"}
          </div>
        }
      >
        <ul class="game-time-list" aria-label="Game time">
          <For each={gameTotals()}>
            {(game) => (
              <li class="game-time-row">
                <GameIcon iconKey={game.iconKey} />
                <span class="game-time-name">{game.gameName}</span>
                <span class="game-time-total">{formatDuration(game.totalSecs)}</span>
                <span class="game-time-last">{formatRelativeTime(game.lastPlayed)}</span>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </>
  );
};

export default ProfileTab;
