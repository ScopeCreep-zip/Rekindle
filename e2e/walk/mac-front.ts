// Bring a test app to the front on macOS (E7.14; evidence
// decisions-from-research-2026-12-08.md Q4).
//
// Since macOS 14 an app's own `activate()` is only a request, and the system
// leaves an app started from a background session behind the one in use, so
// its windows never get system focus (`document.hasFocus()` false; the direct
// chats send read receipts only from a focused window). Only the active app
// can pass activation on. LaunchServices makes an app it opens the active
// one, so a tiny script app, opened with `open`, yields its activation to the
// test app and exits.
//
// The test app itself is still spawned directly: opened as a bundle of its
// own it would answer for its own camera and microphone authorization, and
// macOS would show a permission prompt on every build. No Apple Events and no
// Accessibility API are used, so nothing here can raise a prompt either.

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";

const SCRIPT = `ObjC.import("AppKit");
function run() {
  var args = ObjC.unwrap($.NSProcessInfo.processInfo.arguments).map(function (a) {
    return ObjC.unwrap(a);
  });
  var target = $.NSRunningApplication.runningApplicationWithProcessIdentifier(
    parseInt(args[args.length - 1], 10)
  );
  if (target.isNil()) return;
  $.NSApplication.sharedApplication.yieldActivationToApplication(target);
  target.activateFromApplicationOptions($.NSRunningApplication.currentApplication, 0);
}
`;

function run(cmd: string, args: string[]): void {
  const result = spawnSync(cmd, args, { encoding: "utf8", timeout: 30_000 });
  if (result.status !== 0) {
    throw new Error(`${cmd} failed (exit ${result.status ?? result.signal}): ${result.stderr}`);
  }
}

/** The script app, compiled once into `dir`. */
function activator(dir: string): string {
  const app = path.join(dir, "Rekindle Test Front.app");
  if (existsSync(app)) return app;
  mkdirSync(dir, { recursive: true });
  const source = path.join(dir, "front.js");
  writeFileSync(source, SCRIPT);
  run("/usr/bin/osacompile", ["-l", "JavaScript", "-o", app, source]);
  return app;
}

/**
 * Make the app with process id `pid` the front application. `dir` holds the
 * compiled script app between runs. Whether it worked is for the caller's
 * own check (the cross-device run's `foreground` step): someone using the
 * machine can take the front back at any time.
 */
export function bringToFront(pid: number, dir: string): void {
  run("/usr/bin/open", ["-n", activator(dir), "--args", String(pid)]);
}
