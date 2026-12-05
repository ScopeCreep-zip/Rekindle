#!/usr/bin/env bash
# Linux dev mode with captured logs: plain `pnpm tauri dev` piped
# through tee so the session's tracing output lands in a file other
# tooling can tail (target/debug/rekindle-dev.log) instead of living
# only in the launching terminal's scrollback.
#
# This is a LOG-CAPTURE pipe, not a launch wrapper — Linux launch
# quirks stay in-binary (platform.rs::linux_display_setup) and `tauri
# dev`'s Rust auto-rebuild is untouched. Its beforeDevCommand builds the
# skin validation helper before Vite starts; see
# docs/contributor/development.md.
#
# Usage:  ./scripts/linux-dev.sh        (or: pnpm dev:linux)
#   - log: target/debug/rekindle-dev.log; the previous run's is kept as
#     target/debug/rekindle-dev.prev.log
#   - RUST_LOG is honored when set; the default mirrors the in-binary
#     filter plus the media-plane debug targets — the dropped-frame
#     paths worth a log file in the first place log at debug
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LOG="$ROOT/target/debug/rekindle-dev.log"

export RUST_LOG="${RUST_LOG:-rekindle=info,warn,rekindle_video=debug,rekindle_voice=debug,rekindle_presence::community::poll=debug,rekindle_presence::community::registry=debug,rekindle_protocol::dht::pool::read=debug,rekindle_lib::services::community::routes=debug}"

# A still-running dev instance must exit first — the single-instance
# plugin turns a second launch into a focus-the-old no-op. Take the old
# `tauri dev` CLI down too so two watchers don't fight over
# target/debug. Vite uses a strict port and reports a leftover listener.
desktop_pattern="$ROOT/target/debug/rekindle-desktop"
for pattern in "$ROOT/.*tauri\.js dev" "$desktop_pattern"; do
    if pgrep -f "$pattern" >/dev/null; then
        echo "→ stopping running dev processes ($pattern)"
        pkill -f "$pattern" || true
    fi
done
# The desktop allows up to 60 seconds for graceful shutdown.
for _ in $(seq 1 130); do
    pgrep -f "$desktop_pattern" >/dev/null || break
    sleep 0.5
done
if pgrep -f "$desktop_pattern" >/dev/null; then
    echo "✗ Rekindle Dev is still shutting down. Wait for it to exit and run this script again." >&2
    exit 1
fi

mkdir -p "${LOG%/*}"
# Keep the previous run's log: a shutdown is often what needs explaining.
[ -s "$LOG" ] && mv -f "$LOG" "${LOG%.log}.prev.log"
: >"$LOG"
echo "→ live log: $LOG"
echo "→ RUST_LOG: $RUST_LOG"
cd "$ROOT"
pnpm tauri dev 2>&1 | tee "$LOG"
