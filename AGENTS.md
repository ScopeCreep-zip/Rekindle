# Rekindle

Rekindle rebuilds the classic Xfire gaming chat client as a Tauri 2 desktop app: Rust backend, SolidJS +
TypeScript frontend (Vite, Tailwind CSS 4), Veilid P2P transport, Cap'n Proto wire types, Signal-spec
encryption. The look is 1:1 classic Xfire; the brand is Rekindle. It is pre-release and ships to vulnerable
communities.

This file holds only what every session needs. It never holds status, PR numbers, commit ids or dates:
those go stale and belong where "Where the truth lives" says.

## Commands

```bash
nix develop .#frontend                 # dev shell (toolchain pinned in rust-toolchain.toml)
pnpm install
pnpm tauri dev --no-watch              # run the app

cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p rekindle-desktop --features webdriver-test -- -D warnings
cargo xtask check                      # project guardrails
cargo test --workspace                 # includes the full netsim
pnpm typecheck
pnpm test:app                          # real-app specs (WebdriverIO): solo, peers, native, budget
pnpm test:app:devices
pnpm walk                              # journey walk
```

- Use rustup's pinned toolchain (`~/.cargo/bin` first in `PATH`); a Homebrew cargo shadows it.
- Each worktree has its own `CARGO_TARGET_DIR`, outside the repository; delete it the moment that work
  is pushed, and prune scratch and run folders after every proof. On macOS, agent builds run under
  `taskpolicy -c utility` (never `-b`).

## Where the truth lives

| Question | Source |
| --- | --- |
| What is done, what is next, the landing queue | the lead's plan, `.claude/plans/standards-remediation/00-integration-plan.md` (§3.0 landing order, §4 prerequisites; local, not in the repository) |
| Open pull requests and their state | `gh pr list` (never a list kept in a file) |
| Decisions | `docs/decisions/` (index: `README.md`). An accepted ADR wins over every other document |
| Architecture and specs | `docs/architecture/`, `docs/protocol/overview.md`, `docs/security/` |
| Crates and tiers | `docs/architecture/crates.md`, `crates-tier-detail.md` |
| UI spec | `docs/architecture/ui-skin.md`, `docs/architecture/frontend.md` |
| Veilid behaviour | the veilid-core source at the version `Cargo.lock` pins, and <https://veilid.gitlab.io/developer-book>. Never deepwiki |
| Public feature checklist | `docs/roadmap.md` (the plan wins where they disagree) |

VeilidChat is a lead, never precedent. Policy comes from Signal, Session, Matrix, Discord and the
telecom standards.

## Always

- Before a plan step, read every file it cites on both tracks: desktop (`src-tauri`) and daemon
  (`rekindle-node`, `rekindle-transport`).
- Put domain logic in tier crates and the Host. `src-tauri`, the CLI and the TUI are thin frontends
  (ADR 0010, 0020). The backend owns policy; the frontend renders what the Host says.
- Finish what you start: wire code fully, complete the whole dependency a feature needs, and take
  responsibility for code you wrote.
- Treat unimported or underscored code as an unfinished implementation to complete, not to delete.
- Decide technical, licensing and design questions from research (our ADRs and docs, Veilid's source,
  comparable production apps) and record the decision. Do not hand them to the owner.
- Keep the zero-warnings policy (`deny(warnings)`).
- Validate every real-app test by screenshots reviewed on the machine that took them.
- Commit as the repository's configured no-reply identity; check `git var GIT_AUTHOR_IDENT` first.

## Never

- Never change, patch or fork Veilid. Fix Rekindle to use it as built (ADR 0025).
- Never add `#[allow(...)]` to silence a lint, and never `#[allow(dead_code)]`.
- Never weaken or delete an existing test assertion to make a change pass.
- Never add a fallback or degraded path in place of the real fix.
- Never show Xfire's name, logo, wordmark or URL to the user (see Brand).
- Never hide or remove a control a skin pack authors; map it to a Host action.
- Never port libsignal code (AGPL); implement from the Signal specifications. No MLS (ADR 0012).
- Never use Tauri's `Emitter`, Tauri managed state for the database, or `app.path()` / `dirs::`.
- Never add migration files; edit `crates/rekindle-db/schema/001_init.sql` and bump `SCHEMA_VERSION`.
- Never put user-chosen names, message content, keys or record ids in logs or user-facing errors.
- Never put a personal email address, or any agent attribution or co-author trailer, in a commit, file,
  pull request or message.
- Never move screenshots off the machine that took them, and never start a server or listener to move
  files.
- Never push to the trunk, force-push, run `gh pr merge`, enable auto-merge, or touch repository
  settings or credentials. Those last two are the owner's alone.

## Delivery

- The trunk is `codex/communities-merge-cli-claude-remote`. Work reaches it only by pull request through
  the merge queue.
- One topic per pull request, cut from the trunk. A pull request never contains another open pull
  request's branch.
- **A gated head lands as it is.** Work that is not yet pushed and gated becomes the next pull request;
  it is never added to an open one, and an open one never waits for it.
- Push every commit to its branch at once. Open the pull request as soon as local gates pass and mark it
  ready, because CI skips drafts; CI and the real-app proof then run side by side on the same head.
- Enqueue only when required checks are green and the head carries the `proof/real-app` status, using
  the GraphQL `enqueuePullRequest` mutation.
- CI is the gate. A job that is red for an outside cause is fixed at the cause, never made optional.
- Keep few pull requests open, and finish open ones before starting new ones.
- Before pushing: the full gates on touched crates and their reverse dependencies, and the full
  `cargo xtask check`. Report a pushed commit id only from the push output or `git ls-remote`.

## Brand: Xfire's look, Rekindle's name

- Match classic Xfire's layout and behaviour: frameless transparent windows with a custom titlebar, a
  narrow vertical buddy list, a separate chat window per conversation, a system tray with status
  controls. Skins carry the look; light skins are allowed.
- Built-in skin packs keep their layout and art, but every node that shows Xfire's logo is served the
  Rekindle mark, and no link points at xfire.com. A pack's own branding stays.
- The Rekindle mark is derived from the desktop icon, drawn in the shape of the logo it replaces, and
  takes each skin's colours. Menu labels read "Rekindle" where Xfire's read "Xfire".
- Identifiers in code may keep pack names such as `XfireLogo`; only what the user sees is rebranded.

## Conventions that apply everywhere

- Styling is global CSS under `src/styles/`; no inline utility classes.
- The protocol crates have no Tauri dependency. Only `rekindle-protocol`, `rekindle-transport`,
  `rekindle-node` and, until the GUI flip, `rekindle-desktop` may link veilid-core (ADR 0014).
- SQL on shared tables lives in `rekindle_db::repo`; typed secrets in `rekindle_vault::typed`. Files are
  resolved through `rekindle_utils::paths::DataRoot`.
- Rust to frontend events are typed `WebviewEvent`s delivered per window (ADR 0013); every new event
  needs an `audience()` row.
- Reference open-source Xfire implementations for behaviour only; never copy their code.
- Licence: MIT OR Apache-2.0.

Area rules load with the files they cover: see `.claude/rules/` (Rust and storage, Tauri and IPC,
frontend, real-app tests, protocol and communities).
