# Installing Rekindle

Rekindle is a Tauri 2 desktop application. We target three operating
systems with the standard distribution format for each:

| OS | Format | Notes |
| ---- | -------- | ------- |
| Windows | NSIS installer (`.exe`) | Windows 10 1903+ / Windows 11; uses the system WebView2 runtime |
| macOS | DMG (`.dmg`) | macOS 14 Sonoma or later, both Intel and Apple Silicon; uses the system WebKit |
| Linux | AppImage and `.deb` | x86_64; GTK 3.24 or later, WebKitGTK 4.1 (2.40 or later), matching JavaScriptCoreGTK 4.1, and libsoup 3 |

The macOS floor tracks the oldest macOS release Apple still patches.
On macOS the app renders in the system WebKit, which only receives
security fixes with OS updates, and Rekindle displays content from
peers in it, so an unpatched macOS is not supported. Every release
at or above the floor ships a WebKit with everything the UI's CSS
needs (Safari 16.4: cascade layers and `@property`). The policy lives
in [`../contributor/release-process.md`](../contributor/release-process.md#platform-floor).

> Pre-1.0 status: until the first tagged release lands, we do not
> publish pre-built artifacts. The only install path today is to
> build from source. See
> [`../contributor/development.md`](../contributor/development.md)
> for the full development setup, or follow the per-OS source-build
> notes below.

## Pre-built artifacts (post-1.0)

Once releases ship, install paths will be:

### Windows

1. Download `Rekindle-x.y.z-setup.exe` from the
   [Releases page](https://github.com/ScopeCreep-zip/Rekindle/releases).
2. Run the installer. Windows SmartScreen may warn that the
   publisher is new — click **More info** → **Run anyway** until the
   first signed release.
3. The installer registers the `rekindle://` URL scheme so invite
   links work from a browser.

### macOS

1. Download `Rekindle-x.y.z.dmg` from the Releases page.
2. Open the DMG and drag **Rekindle.app** into **Applications**.
3. The first launch needs **Right-click → Open** because the app is
   not yet notarised by Apple.

### Linux

Two formats are published:

**AppImage** (most distros):

```sh
chmod +x Rekindle-x.y.z.AppImage
./Rekindle-x.y.z.AppImage
```

**Debian / Ubuntu:**

```sh
sudo dpkg -i rekindle_x.y.z_amd64.deb
sudo apt --fix-broken install   # in case dependencies are missing
```

WebKitGTK 4.1 at version 2.40 or later must be available (the
`.deb` depends on `libwebkit2gtk-4.1-0 (>= 2.40)`). Ubuntu 24.04 and
Pop!_OS 24.04 ship 2.44 in the default repos, and their updates carry
newer releases.

## Building from source

If you are running pre-1.0 or want to track the bleeding edge, build
from source:

### Prerequisites

| Component | Minimum | Notes |
| ----------- | --------- | ------- |
| Rust | 1.94.1 | Selected by [`rustup`](https://rustup.rs/) in the checkout |
| Node.js | 22 | Use [`nvm`](https://github.com/nvm-sh/nvm) or [`fnm`](https://github.com/Schniz/fnm) |
| pnpm | 9+ | `npm install -g pnpm` |
| OS deps | varies | See per-OS section below |

The project ships a Nix flake (`flake.nix`) that provides every
dependency hermetically. If you have Nix with flakes enabled:

```sh
nix develop .#frontend
pnpm install
pnpm tauri dev
```

This is the recommended path for contributors because every
dependency version is pinned.

### Without Nix

#### Linux (Debian/Ubuntu)

The Linux release and CI builds use Ubuntu 24.04, which supplies the
PipeWire version required by the native audio backend.

```sh
sudo apt install \
    libwebkit2gtk-4.1-dev libjavascriptcoregtk-4.1-dev libgtk-3-dev \
    libayatana-appindicator3-dev librsvg2-dev libssl-dev libsoup-3.0-dev libxdo-dev pkg-config \
    build-essential curl

# Install Rust + Node toolchains via rustup / nvm.
pnpm install
pnpm tauri dev   # development run
pnpm bundle # produce AppImage + .deb
```

#### macOS

```sh
xcode-select --install   # if you don't already have CLT

# Install Rust + Node via your package manager of choice.
pnpm install
pnpm tauri dev
pnpm bundle         # produces .dmg
```

#### Windows

```powershell
# Install Visual Studio 2022 or later with the "Desktop development
# with C++" workload. WebView2 ships with Windows 11 by default; on
# Windows 10 you may need to install Microsoft's WebView2 Runtime.

# Install Rust + Node + pnpm via your package manager.
pnpm install
pnpm tauri dev
pnpm bundle         # produces NSIS .exe installer
```

## What gets installed where

Rekindle keeps its files in three per-user folders, named after the app
identifier `com.rekindle.app` (the same folders on every Rekindle program:
the desktop app, `rekindled` and the CLI).

| OS | Data folder | Config folder | Logs |
| ---- | ------------- | --------------- | ------ |
| Windows | `%APPDATA%\com.rekindle.app\` | `%APPDATA%\com.rekindle.app\` | `%LOCALAPPDATA%\com.rekindle.app\logs\` |
| macOS | `~/Library/Application Support/com.rekindle.app/` | the data folder | `~/Library/Logs/com.rekindle.app/` |
| Linux | `~/.local/share/com.rekindle.app/` | `~/.config/com.rekindle.app/` | `~/.local/share/com.rekindle.app/logs/` |

In the data folder:

- `state/identities.json` — the list of identities on this device (public
  key, display name, creation time), shown on the login screen.
- `state/<identity_pubkey>.db` — that identity's encrypted database
  (SQLCipher): messages, friends, communities and settings.
- `state/<identity_pubkey>.vault` + `state/<identity_pubkey>.vault.hdr` —
  that identity's encrypted vault (its keys) and the header that holds
  the passphrase-derivation parameters.
- `state/<identity_pubkey>.files/` — that identity's Lost Cargo file
  chunks, in directories with hashed names.
- `state/veilid/` — Veilid node storage.
- `state/layout-version` — the storage version this folder was laid out
  for; when it differs from the app's, everything under `state/` is
  reset.
- `node.lock` — held while a Rekindle node runs on this folder, so only
  one runs at a time.

In the config folder: `config.toml` (your settings) and `agent-keys/`
(the keys the CLI and TUI use to connect to the background service).

If you want to **wipe and start over** (forget all identities, all
communities, all messages), close the app and delete the
`com.rekindle.app` data, config and log folders above. There is no
central account to also
delete — your identity exists only in your local vault.

## URL-scheme registration

The installer registers the `rekindle://` URL scheme so that invite
links (`rekindle://invite/...`) launch Rekindle when clicked from a
browser. On Linux this requires a `.desktop` file in
`~/.local/share/applications/`; the `.deb` and AppImage versions
both install one.

If invite links aren't being captured by Rekindle, check your OS's
default-application settings for the `rekindle` URL scheme.

## Autostart

Rekindle includes the Tauri `autostart` plugin. To launch Rekindle on
system login, open **Settings → General → Launch on login**. The
autostart entry is registered with the OS's standard mechanism
(Login Items on macOS, registry `Run` key on Windows, `.desktop` in
`autostart/` on Linux).

## Uninstall

| OS | How |
| ---- | ----- |
| Windows | Settings → Apps → Rekindle → Uninstall |
| macOS | Drag `Rekindle.app` to Trash; optionally delete `~/Library/Application Support/com.rekindle.app/` |
| Linux (`.deb`) | `sudo apt remove rekindle` |
| Linux (AppImage) | Delete the `.AppImage` file; optionally delete `~/.local/share/com.rekindle.app/` |

Uninstalling does **not** delete your identity vault by default — if
you reinstall later, your friends, communities, and history come
back. To fully wipe, also delete the app-data directory listed
above.
