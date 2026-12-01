#!/usr/bin/env bash
# macOS dev mode WITH camera: wrap the dev binary in a minimal .app.
#
# WebKit's GPU helper process resolves its camera sandbox extension
# against the host app's BUNDLE identity — a bare `pnpm tauri dev`
# binary has none, so `getUserMedia({video})` always fails with
# "Could not create a 'com.apple.webkit.camera' sandbox extension" /
# "No AVVideoCaptureSource device" no matter what TCC grants exist
# (tauri-apps/tauri#11951: fails in dev, works in the built app).
# This script builds the SAME dev binary `tauri dev` runs (it loads
# the Vite dev server at devUrl, so frontend hot-reload still works),
# wraps it and the skin validation helper in a .app shell, and launches it via
# LaunchServices so macOS attributes camera access to the bundle.
#
# Usage:  ./scripts/mac-dev-app.sh
#   - starts or reuses this checkout's Vite dev server on :1430
#   - rebuilds the debug app and skin helper (re-run after Rust changes;
#     frontend changes hot-reload as usual)
#   - first camera use prompts for "Rekindle Dev" — accept it
#   - a previously-declined prompt: tccutil reset Camera com.rekindle.app.dev
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
APP_DIR="$ROOT/target/debug/dev-bundle/Rekindle Dev.app"
MACOS_DIR="$APP_DIR/Contents/MacOS"
VITE_LOG="${TMPDIR:-/tmp}/rekindle-vite-dev.log"

# Rekindle resets older state layouts at startup. Refuse before building
# or launching so a dev checkout cannot erase the existing local profile.
layout_file="$HOME/Library/Application Support/com.rekindle.app/state/layout-version"
if [ -f "$layout_file" ]; then
    saved_layout=$(cat "$layout_file")
    app_layout=$(sed -nE 's/^pub const SCHEMA_VERSION: i64 = ([0-9]+);$/\1/p' \
        "$ROOT/crates/rekindle-db/src/open.rs")
    if [ "$saved_layout" != "$app_layout" ]; then
        printf '✗ The existing profile uses layout %s. This checkout uses layout %s.\n' \
            "$saved_layout" "$app_layout" >&2
        printf 'Starting the app would reset that profile. The launcher stopped before opening it.\n' >&2
        exit 1
    fi
fi

# Rekindle's dev server runs on :1430 (NOT the Tauri scaffold default
# 1420), so it coexists with other Tauri/Vite projects on this machine
# instead of colliding — a collision on 1420 silently loaded a different
# app's frontend into the Rekindle shell. Probe via the system resolver
# (Vite binds the IPv6 loopback [::1], so a raw 127.0.0.1 check can report
# DOWN while the server is fine).
#   vite_up     — is anything answering on :1430?
# A title match alone can pick up a different Rekindle worktree, whose
# frontend may expect a different native command or skin API.
vite_up() {
    curl -s -o /dev/null --max-time 2 "http://localhost:1430/" 2>/dev/null
}
vite_from_checkout() {
    local pids pid
    curl -fsS --max-time 2 "http://localhost:1430/" 2>/dev/null | grep -F '<title>Rekindle</title>' >/dev/null || return 1
    pids=$(lsof -nP -iTCP:1430 -sTCP:LISTEN -t) || return 1
    for pid in $pids; do
        lsof -a -p "$pid" -d cwd -Fn | grep -Fx "n$ROOT" >/dev/null || return 1
    done
}

# 1. Frontend dev server (devUrl http://localhost:1430).
if vite_up; then
    if ! vite_from_checkout; then
        echo "✗ Port 1430 is in use by a server outside $ROOT." >&2
        echo "  Stop that server before starting this checkout's dev app." >&2
        exit 1
    fi
    echo "→ reusing the Rekindle Vite dev server already on :1430"
else
    echo "→ starting Vite dev server (log: $VITE_LOG)"
    (cd "$ROOT" && nohup pnpm dev >"$VITE_LOG" 2>&1 &)
    for _ in $(seq 1 120); do
        vite_from_checkout && break
        sleep 0.5
    done
    vite_from_checkout || {
        echo "✗ Rekindle Vite did not come up on :1430 — see $VITE_LOG" >&2
        exit 1
    }
fi

# 2. Dev binary — plain debug build, WITHOUT tauri/custom-protocol, so
#    the webview loads devUrl exactly like `pnpm tauri dev`.
echo "→ building dev app and skin helper"
cd "$ROOT"
# Read Cargo's actual executable paths for custom target directories and targets.
executables=$(cargo build -p rekindle-desktop -p rekindle-skin \
    --bin rekindle-desktop --bin rekindle-skin-helper --message-format=json-render-diagnostics |
    node --input-type=module -e '
        import { createInterface } from "node:readline";
        const binaries = new Map();
        for await (const line of createInterface({ input: process.stdin })) {
            const message = JSON.parse(line);
            if (message.reason === "compiler-artifact" && message.executable) {
                binaries.set(message.target.name, message.executable);
            }
        }
        for (const name of ["rekindle-desktop", "rekindle-skin-helper"]) {
            if (!binaries.has(name)) throw new Error("Cargo did not produce " + name);
            console.log(binaries.get(name));
        }
    ')
desktop_binary=${executables%%$'\n'*}
skin_helper=${executables#*$'\n'}

# 3. Stop this checkout's app before replacing files in its bundle.
if old_pid=$(pgrep -fx "$MACOS_DIR/rekindle-desktop"); then
    echo "→ stopping the running Rekindle Dev instance"
    kill -TERM "$old_pid" 2>/dev/null || true
    # The desktop allows up to 60 seconds for graceful shutdown.
    for _ in $(seq 1 130); do
        kill -0 "$old_pid" 2>/dev/null || break
        sleep 0.5
    done
    if kill -0 "$old_pid" 2>/dev/null; then
        echo "✗ Rekindle Dev is still shutting down. Wait for it to exit and run this script again." >&2
        exit 1
    fi
fi

# Assemble the .app shell. The binary already embeds the usage
#    strings (tauri-build embed-plist of src-tauri/Info.plist); the
#    bundle plist adds the identity macOS needs for TCC + the WebKit
#    GPU-helper sandbox extension. Keep the usage strings in BOTH in
#    sync with src-tauri/Info.plist.
#
#    TCC pins camera/mic grants to the AD-HOC binary's cdhash — every
#    Rust rebuild invalidates them SILENTLY (WebKit then sees an empty
#    device list: getUserMedia fails OverconstrainedError, WebKit bug
#    177126 shape). Detect a changed binary and reset the grants so
#    the next capture re-prompts ONCE instead of failing silently.
#    (A stable codesigning identity would avoid the re-prompt; none is
#    configured on this machine.)
echo "→ assembling $APP_DIR"
mkdir -p "$MACOS_DIR"
if [ -f "$MACOS_DIR/rekindle-desktop" ] \
    && ! cmp -s "$desktop_binary" "$MACOS_DIR/rekindle-desktop"; then
    echo "→ binary changed — resetting stale TCC camera/mic grants (one new prompt)"
    tccutil reset Camera com.rekindle.app.dev >/dev/null 2>&1 || true
    tccutil reset Microphone com.rekindle.app.dev >/dev/null 2>&1 || true
fi
# Replace, never overwrite: copying over the old file keeps its inode, and
# the kernel's cached code-signing data for that file no longer matches the
# new bytes, so the launch fails ("Launchd job spawn failed", POSIX 162).
rm -f "$MACOS_DIR/rekindle-desktop" "$MACOS_DIR/rekindle-skin-helper"
cp "$desktop_binary" "$MACOS_DIR/rekindle-desktop"
cp "$skin_helper" "$MACOS_DIR/rekindle-skin-helper"
cat >"$APP_DIR/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleIdentifier</key>
	<string>com.rekindle.app.dev</string>
	<key>CFBundleName</key>
	<string>Rekindle Dev</string>
	<key>CFBundleExecutable</key>
	<string>rekindle-desktop</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>0.0.1</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSCameraUsageDescription</key>
	<string>Rekindle uses your camera for video calls in voice channels and direct calls.</string>
	<key>NSMicrophoneUsageDescription</key>
	<string>Rekindle uses your microphone for voice chat in voice channels and direct calls.</string>
	<key>NSCameraUseContinuityCameraDeviceType</key>
	<true/>
</dict>
</plist>
PLIST
# Sign the bundle as a bundle (ad hoc): the linker's signature covers only
# the bare binary, and a bundle whose Info.plist is not sealed fails
# verification ("code has no resources but signature indicates they must
# be present").
codesign --force --sign - "$APP_DIR" >/dev/null

# 4. Launch through LaunchServices (NOT by exec'ing the binary — the
#    bundle attribution comes from how it's launched; running the
#    binary from a terminal would re-attribute TCC to the terminal).
#    `open --stdout/--stderr` captures the app's tracing output, which
#    otherwise goes nowhere; we then tail it live.
APP_LOG="$ROOT/target/debug/dev-bundle/rekindle-dev.log"
echo "→ launching Rekindle Dev.app (log: $APP_LOG)"
# Keep the previous run's log: a shutdown is often what needs explaining.
[ -s "$APP_LOG" ] && mv -f "$APP_LOG" "${APP_LOG%.log}.prev.log"
: >"$APP_LOG"
# LaunchServices does not hand the shell's environment to the app, so the
# log filter is passed explicitly. Same default as scripts/linux-dev.sh:
# the voice/video paths plus the presence scan and member-route resolve
# diagnostics, which say why a peer is or is not visible and reachable.
RUST_LOG="${RUST_LOG:-rekindle=info,warn,rekindle_video=debug,rekindle_voice=debug,rekindle_presence::community::poll=debug,rekindle_presence::community::registry=debug,rekindle_protocol::dht::pool::read=debug,rekindle_lib::services::community::routes=debug}"
open --env "RUST_LOG=$RUST_LOG" --stdout "$APP_LOG" --stderr "$APP_LOG" "$APP_DIR"
echo "✓ running — Rust changes need a re-run of this script; frontend hot-reloads"
echo "── live logs (Ctrl-C stops the tail, NOT the app) ──"
exec tail -f "$APP_LOG"
