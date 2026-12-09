# Development Guide

## Commit Identity

This repository is public, so every address on a commit (author, committer and any
`Co-authored-by` trailer) is published with it, and stays in clones and forks. Commit with your
GitHub no-reply address, never a personal, work or machine address. The Lint job "Secrets
(gitleaks)" fails a pull request whose commits carry any other address.

1. On GitHub, open Settings → Emails and turn on **Keep my email addresses private** and
   **Block command line pushes that expose my email**. That page shows your no-reply address,
   `<id>+<login>@users.noreply.github.com`.
2. Set it for this repository (or globally, if you want it everywhere):

   ```bash
   git config user.name "<your GitHub login>"
   git config user.email "<id>+<login>@users.noreply.github.com"
   ```

3. Check before you commit: `git var GIT_AUTHOR_IDENT` and `git var GIT_COMMITTER_IDENT` both
   show the no-reply address. Don't override it with `git -c user.email=…` or the
   `GIT_AUTHOR_EMAIL` / `GIT_COMMITTER_EMAIL` variables. A tool or script that commits for you
   reads the repository's own `git config user.*`.

4. Turn on the pre-push hook once per clone: `git config core.hooksPath scripts/git-hooks`.
   It refuses a push whose new commits carry any other address, or add a line holding your
   global git address or your machine's hostname (a config file, a pasted log, a path).

If a commit already carries another address, re-author it before you push, for example
`git commit --amend --reset-author --no-edit` for the last commit, or `git rebase -r <base>
--exec 'git commit --amend --reset-author --no-edit'` for a branch that is not yet shared.

## Environment Setup

### Konductor (Recommended on Linux)

[Konductor](https://github.com/braincraftio/konductor) is a Nix flake providing
a reproducible development environment. Rekindle's `frontend` devshell includes
dependencies for Tauri 2 development.

**Prerequisites:** Nix package manager with flakes enabled.

```bash
# Enable flakes (if not already)
echo "experimental-features = nix-command flakes" >> ~/.config/nix/nix.conf

# Enter the dev environment
cd Rekindle
nix develop .#frontend
```

The `frontend` shell provides:

| Tool | Purpose |
| ------ | --------- |
| Rust 1.100.1 | Backend compilation (cargo, clippy, rust-analyzer) |
| Node.js 22 | Frontend tooling |
| pnpm | Package management |
| GTK 3.24+, WebKitGTK 4.1 (2.40+), JavaScriptCoreGTK 4.1, libsoup 3 | Tauri 2 Linux dependencies |
| OpenSSL | TLS support |
| Cap'n Proto compiler | Build-time schema generation |
| 13 linters | Code quality (hermetic configs) |
| 8 formatters | Code formatting (hermetic configs) |

Use the `frontend` shell on Linux and manual setup on macOS and Windows.

### Manual Setup (macOS / Non-Nix)

**Rust:**

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- --default-toolchain none
# From the checkout, rustup selects Rust 1.100.1 via rust-toolchain.toml.
rustup show
```

**Node.js:**

```bash
# Install Node.js 22+ via nvm, fnm, or system package manager
npm install -g pnpm
```

**Cap'n Proto compiler** (`capnp`):

```bash
# macOS
brew install capnp

# Debian/Ubuntu
sudo apt install capnproto

# Windows: download release and set capnp on PATH
```

**Tauri 2 System Dependencies:**

Linux (Debian/Ubuntu) requires WebKitGTK 4.1 version 2.40 or later,
its matching JavaScriptCoreGTK 4.1, GTK 3.24 or later, and libsoup 3.
Ubuntu 24.04 also supplies the PipeWire headers required by the audio backend.

```bash
sudo apt update
sudo apt install libwebkit2gtk-4.1-dev libjavascriptcoregtk-4.1-dev \
  libgtk-3-dev libsoup-3.0-dev pkg-config build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

macOS:

```bash
xcode-select --install
```

### Windows Setup

**Prerequisites:**

- [Visual Studio 2026](https://visualstudio.microsoft.com/downloads/) (or 2022)
  with the **"Desktop development with C++"** workload
- [CMake](https://cmake.org/download/) (`winget install Kitware.CMake`)
- [Rust](https://rustup.rs/) (`winget install Rustlang.Rustup`)
- [Node.js](https://nodejs.org/) LTS (`winget install OpenJS.NodeJS.LTS`)
- [pnpm](https://pnpm.io/) (`npm install -g pnpm`)
- [Cap'n Proto](https://capnproto.org/install.html) — download the Windows
  release and extract to `%LOCALAPPDATA%\capnproto\`. The build system will
  automatically find it.

The "Desktop development with C++" workload is required — it registers the
Windows SDK library paths that CMake needs to detect the MSVC compiler.

**Building on Windows:**

```powershell
pnpm install
pnpm tauri dev
```

CMake auto-detects the Visual Studio installation and MSVC compiler.

### macOS Camera: Requires the Bundled App (Not `tauri dev`)

**`pnpm tauri dev` cannot capture camera video on macOS.** WebKit pulls
camera frames in its sandboxed GPU helper process, which resolves its
capture sandbox extension against the host app's *bundle* identity. An
unbundled dev binary has none, so `getUserMedia({video})` rejects with
`NotAllowedError: … No AVVideoCaptureSource device` even when host TCC
is authorized and the per-origin prompt was granted
(tauri-apps/tauri#11951 — fails in dev, works in the built app).

To test camera on macOS, use the dev-bundle wrapper — it runs the SAME
dev binary `tauri dev` runs (Vite dev server, frontend hot-reload)
inside a minimal `.app` shell so macOS attributes camera access to a
bundle. Built-in skins are embedded. The helper validates imported skins.

```bash
pnpm dev:mac        # scripts/mac-dev-app.sh
```

Re-run it after Rust changes (frontend changes hot-reload). First
camera use prompts for **Rekindle Dev** (`com.rekindle.app.dev`) —
accept it; a previously-declined prompt needs
`tccutil reset Camera com.rekindle.app.dev`.

The full bundled build also works when you want the production shape:

```bash
pnpm bundle --debug --bundles app
open target/debug/bundle/macos/Rekindle.app
```

- First camera use in the bundle: a TCC prompt naming **Rekindle**
  (the grant lands on Rekindle's bundle id). Accept it.
- The bundle carries `src-tauri/Info.plist` (usage strings +
  `NSCameraUseContinuityCameraDeviceType` for iPhone Continuity
  Cameras) and `src-tauri/Entitlements.plist` (camera + audio-input),
  both required.
- A previously-declined prompt can't be re-shown by the app. Clear it
  with `tccutil reset Camera <bundle-id>` (id from `tauri.conf.json`
  → `identifier`), then relaunch.
- The host app still requests AVCapture authorization up front
  (`src-tauri/src/platform.rs::enable_webview_media_capture`, macOS
  arm); the outcome logs under `rekindle_video::permissions`.

Everything else — voice (native cpal capture), messaging, presence —
works fine under `pnpm tauri dev`; only WebView camera capture needs
the bundle. (In dev mode, TCC additionally attributes any grant to the
terminal/IDE that launched the binary — a second reason dev-mode
camera prompts behave confusingly.)

### Linux: `pnpm dev:linux` — Log Capture Only, No Launch Wrapper (Deliberate)

The macOS wrapper exists ONLY because macOS WebKit's GPU helper grants
camera by the host app's bundle identity. WebKitGTK has no GPU-helper
bundle attribution — it opens `/dev/video*` directly, so dev-mode
camera capture just works. Do NOT add a Linux launch wrapper:

- the launch-environment quirks Linux does have are handled inside the
  binary (`src-tauri/src/platform.rs::linux_display_setup`, before the
  builder, identically in dev and prod): Wayland socket discovery,
  the NVIDIA-gated `WEBKIT_DISABLE_DMABUF_RENDERER` (NVIDIA-only on
  purpose — unconditional broke pointer input on Mesa/Wayland), and
  the Nix GUI-stack `LD_LIBRARY_PATH` scrub;
- a wrapper would trade away `tauri dev`'s Rust auto-rebuild for
  nothing.

What Linux DOES get is a log-capture pipe: `pnpm dev:linux`
(`scripts/linux-dev.sh`) runs plain `pnpm tauri dev` through `tee`, so
the session's tracing output lands in `target/debug/rekindle-dev.log`
(truncated each run) as well as the terminal — bare `tauri dev` output
otherwise exists only in the launching terminal's scrollback, which
nothing else can read. The script stops a still-running dev instance
first (the single-instance plugin turns a second launch into a
focus-the-old no-op) and defaults `RUST_LOG` to the in-binary filter
plus `rekindle_video=debug,rekindle_voice=debug` — the media-plane
dropped-frame paths log at debug. Auto-rebuild is untouched: `tauri
dev` itself runs unwrapped.

### Debugging a Running App: Attach Is Refused (Deliberate)

Both processes that hold secrets, the GUI and `rekindled`, harden
themselves first thing in `main` (plan E7.1,
`crates/rekindle-node/src/host/hardening.rs` `forbid_core_dumps`):
`RLIMIT_CORE` is set to 0 (soft and hard) on macOS and Linux, and on
Linux `prctl(PR_SET_DUMPABLE, 0)` marks the process not dumpable. Two
consequences for development, both intended:

- **No core files.** A crash leaves no core dump to load afterwards
  (the hard limit is 0, so `ulimit -c unlimited` in the launching shell
  does not bring it back). Reproduce the crash under the debugger.
- **No attaching on Linux.** With `PR_SET_DUMPABLE` 0, the kernel's
  ptrace access check refuses `PTRACE_ATTACH` from any process without
  `CAP_SYS_PTRACE`, including your own debugger running as the same user
  (ptrace(2), "Ptrace access mode checking"). `gdb -p` / `lldb -p` on a
  running Rekindle fails with "Operation not permitted". This is the
  protection itself: it is what keeps other same-user processes (malware
  in the session) from reading the keys out of the app's memory, as the
  threat model's I7 row describes. Do not add a switch to turn it
  off.

To diagnose a crash or hang, **launch the app under the debugger from
the start**, so the debugger is the tracer before the hardening runs (an
existing tracer stays attached):

```bash
# GUI (debug build), Linux or macOS
cargo build -p rekindle-desktop
gdb --args target/debug/rekindle-desktop     # or: lldb -- target/debug/rekindle-desktop

# Daemon
cargo build -p rekindle-node --bin rekindled
gdb --args target/debug/rekindled
```

Use a throwaway identity: a debugger reads every secret in the process.

## Build Commands

```bash
# Install frontend dependencies
pnpm install

# Development (hot-reload for both frontend and Rust)
pnpm tauri dev

# Production build
pnpm bundle
```

## Testing

### Rust Unit Tests

```bash
# All workspace crates (22 members)
cargo test --workspace

# Specific crate examples
cargo test -p rekindle-types
cargo test -p rekindle-secrets
cargo test -p rekindle-codec
cargo test -p rekindle-records
cargo test -p rekindle-gossip
cargo test -p rekindle-governance
cargo test -p rekindle-dm
cargo test -p rekindle-files
cargo test -p rekindle-link-preview
cargo test -p rekindle-video
cargo test -p rekindle-sync
cargo test -p rekindle-protocol
cargo test -p rekindle-crypto
cargo test -p rekindle-game-detect
cargo test -p rekindle-voice
```

`rekindle-governance` ships property-based tests with proptest regression
seeds in `crates/rekindle-governance/proptest-regressions/merge.txt` —
do not delete that file.

Rust backend commands extract `_core` functions (e.g., `create_identity_core`,
`login_core`) that can be tested without a Tauri `AppHandle`.

### Real-App Testing

The UI is tested in the real desktop app, never in a browser with mocked
IPC (see [`testing.md`](testing.md)):

- `pnpm test:app` builds a debug app with the cargo feature
  `webdriver-test` and drives it with WebdriverIO through the app's
  embedded, token-guarded WebDriver server
  (`crates/vendor/tauri-plugin-wdio-webdriver`). It runs the one-user
  specs (`e2e/app/wdio.conf.ts`, `e2e/app/specs/solo/`), then the
  two-user alice/bob specs (`e2e/app/wdio.peers.conf.ts`,
  `e2e/app/specs/peers/`). Each app gets its own temp data root, port
  and token (`e2e/app/launcher.ts`).
- `pnpm test:app:devices` runs the camera/microphone specs
  (`e2e/app/specs/devices/`); on macOS run it from your own terminal.
- `pnpm walk` runs the older real-app row walk (`e2e/walk/`).
- The suite needs a desktop session, so CI does not run it.

### Linting

```bash
# Rust
cargo clippy --workspace -- -D warnings
cargo fmt --all --check

# Frontend
pnpm tsc --noEmit
```

## Code Conventions

### Serde Attributes

All Rust IPC structs must use `#[serde(rename_all = "camelCase")]` to match
JavaScript naming conventions.

Channel event enums use adjacently tagged serialization:

```rust
#[serde(rename_all = "camelCase", tag = "type", content = "data")]
```

The `UserStatus` enum uses lowercase serialization:

```rust
#[serde(rename_all = "lowercase")]  // → "online", "away", "busy", "offline", "invisible"
```

### Zero Warnings Policy

The workspace enforces `deny(warnings)` plus restriction lints:

```toml
[workspace.lints.rust]
warnings = "deny"
unused-imports = "deny"
dead-code = "deny"
unused-variables = "deny"
unsafe-op-in-unsafe-fn = "warn"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }
pedantic = { level = "warn", priority = -1 }

# Restriction lints — enforce code quality
dbg-macro = "deny"
todo = "deny"
unimplemented = "deny"
undocumented-unsafe-blocks = "deny"
print-stdout = "warn"
print-stderr = "warn"
```

`#[allow(dead_code)]` is never used. All code must be fully wired. Don't
silence size/complexity lints — refactor into smaller helpers instead.

### Tailwind CSS

Global styles only. No inline Tailwind utility classes in component JSX. All
styling is done via `@apply` in `src/styles/global.css` and the Xfire-theme
CSS files.

### Database Schema

The schema is defined in `crates/rekindle-db/schema/001_init.sql`. There are no
migration files — the schema is edited directly since it is not yet deployed
to production. Queries on the tables more than one host uses belong in
`rekindle_db::repo`; `cargo xtask check-sqlite` rejects SQL outside the
storage crates.

The `SCHEMA_VERSION` constant in `crates/rekindle-db/src/open.rs` is incremented whenever
`001_init.sql` changes. On startup, if the stored version does not match,
all SQLite tables are dropped, the vault files (and their salt sidecars) are
deleted and the Veilid local storage is wiped. This keeps the data stores
synchronised. The files live under the shared data root; see
[`data-layer.md`](../architecture/data-layer.md#data-root).

### Concurrency

- `parking_lot` guards are `!Send` — clone data out before `.await` points
- `Veilid RoutingContext` and `VeilidAPI` are `Arc`-based and `Clone` — clone
  from `NodeHandle` before async DHT or routing calls
- The database is `state.db.current()` (`rekindle_db::DbHandle` → `Db`, an
  async wrapper around `rusqlite` on a dedicated background thread). Use the
  `db_helpers` module (`db_call`, `db_fire`)
- `cpal::Stream` is `!Send` on macOS — audio streams live on dedicated OS
  threads, communicating via `mpsc` channels

### Crate Tier Hierarchy

The Rust crates form a strict dependency hierarchy. **Lower tiers know
nothing about higher tiers.** Crypto operations are confined to
`rekindle-secrets` (Tier 2); no other crate may import `ed25519-dalek`,
`x25519-dalek`, `aes-gcm`, or `hkdf` directly. The CRDT merge in
`rekindle-governance` (Tier 6) is a pure function — no I/O, no async, no
side effects. See [`../architecture/crates.md`](../architecture/crates.md) for the full layout.

### Argon2 Performance

Debug-mode Argon2 is extremely slow. The workspace optimizes crypto packages
even in dev builds:

```toml
[profile.dev.package.argon2]
opt-level = 3
[profile.dev.package.aes-gcm]
opt-level = 3
[profile.dev.package.blake3]
opt-level = 3
[profile.dev.package.scrypt]
opt-level = 3
```

`rekindle-vault` depends on the `argon2` crate directly. Additional
service surfaces (`rekindle-events`, `event_dispatch`, the
`*_runtime.rs` orchestration in `src-tauri/src/services/`) are
documented in [`../architecture/tauri-modules.md`](../architecture/tauri-modules.md)
and [`../architecture/services-pattern.md`](../architecture/services-pattern.md).

## Environment Variables

| Variable | Purpose | Default |
| ---------- | --------- | --------- |
| `REKINDLE_APP_NO_BUILD` | `1` makes `pnpm test:app` reuse the last debug build | unset |
| `CARGO_TARGET_DIR` | Where cargo builds; the real-app suite looks for the app there | `target/` |
| `RUST_LOG` | Tracing filter (default: `rekindle=info,warn`; Veilid logs under facility targets such as `rtab`, `stor`, `net`, `rpc`, never `veilid_core`) | unset |

## IDE Setup

### VS Code

Recommended extensions:

- `tauri-apps.tauri-vscode` — Tauri integration
- `rust-lang.rust-analyzer` — Rust language server
- `bradlc.vscode-tailwindcss` — Tailwind CSS IntelliSense
- `biomejs.biome` — TypeScript linting

### Neovim

Konductor's devshell includes Neovim with rust-analyzer, TypeScript LSP,
Tailwind CSS LSP, and other language servers pre-configured.
