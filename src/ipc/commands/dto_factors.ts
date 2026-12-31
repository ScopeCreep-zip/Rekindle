// What opens an identity besides its passphrase (`commands::factors`).

/** An SSH key, as `ssh-add -l` shows it. */
export interface SshKeyView {
  fingerprint: string;
  comment: string;
}

/** What opens the unlocked identity besides its passphrase. */
export interface FactorsView {
  keyring: boolean;
  sshKeys: SshKeyView[];
  /** The user's agent holds these; they are not enrolled and can be. */
  agentKeys: SshKeyView[];
}
