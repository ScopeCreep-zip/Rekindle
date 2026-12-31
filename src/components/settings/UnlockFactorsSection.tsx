import { type Component, createSignal, For, onMount, Show } from "solid-js";
import { commands } from "../../ipc/commands";
import { isCancelled } from "../../ipc/commands/dto";
import type { FactorsView, SshKeyView } from "../../ipc/commands/dto_factors";
import { errorMessage } from "../../utils/error";

/// What opens this identity besides its passphrase: this system's keyring and
/// the user's SSH keys. The Host reviews each change (Protected: it asks for
/// the identity's passphrase).
const UnlockFactorsSection: Component = () => {
  // `null` until read: nothing is claimed about what opens the identity.
  const [factors, setFactors] = createSignal<FactorsView | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);

  async function load(): Promise<void> {
    try {
      setFactors(await commands.listFactors());
    } catch (e) {
      setError(`Not loaded: ${errorMessage(e)}`);
    }
  }
  onMount(() => void load());

  async function change(run: () => Promise<unknown>): Promise<void> {
    if (busy()) return;
    setBusy(true);
    setError(null);
    try {
      await run();
    } catch (e) {
      // A cancelled review is the user's choice, not a failure.
      if (!isCancelled(e)) setError(errorMessage(e));
    }
    await load();
    setBusy(false);
  }

  async function revokeKeyring(): Promise<void> {
    await commands.revokeKeyring();
    await commands.forgetKeyring();
  }

  const row = (key: SshKeyView, action: string, run: () => Promise<unknown>) => (
    <div class="blocked-user-item">
      <span class="buddy-name">
        {key.comment} {key.fingerprint}
      </span>
      <button
        type="button"
        class="form-btn-secondary"
        aria-label={`${action} ${key.comment || key.fingerprint}`}
        disabled={busy()}
        onClick={() => void change(run)}
      >
        {action}
      </button>
    </div>
  );

  return (
    <>
      <div class="settings-section-title">Unlock Without a Passphrase</div>
      <div class="settings-hint">
        Whoever can use an enrolled keyring or SSH key can open this identity. Your passphrase
        always works. Revoking one replaces this identity's keys, so it opens no copy of your files
        from before either.
      </div>
      <Show when={error()}>
        <div class="form-error" role="alert">
          {error()}
        </div>
      </Show>
      <Show when={factors()}>
        {(held) => (
          <>
            <label class="settings-option">
              <input
                type="checkbox"
                checked={held().keyring}
                disabled={busy()}
                onChange={(e) => {
                  // The box shows what the Host holds, not what was clicked.
                  e.currentTarget.checked = held().keyring;
                  void change(held().keyring ? revokeKeyring : commands.enrolKeyring);
                }}
              />
              <span class="buddy-name">This system's keyring</span>
            </label>
            <For each={held().sshKeys}>
              {(key) => row(key, "Revoke", () => commands.revokeSshKey(key.fingerprint))}
            </For>
            <For each={held().agentKeys}>
              {(key) => row(key, "Enroll", () => commands.enrolSshKey(key.fingerprint))}
            </For>
            <Show when={held().sshKeys.length === 0 && held().agentKeys.length === 0}>
              <div class="settings-hint">
                No SSH keys. Add an Ed25519 or RSA key to your SSH agent to enroll it.
              </div>
            </Show>
          </>
        )}
      </Show>
    </>
  );
};

export default UnlockFactorsSection;
