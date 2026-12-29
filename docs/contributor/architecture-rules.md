# Architecture Rules — The Binding Hierarchy

This is the binding rule set for Rekindle's tier hierarchy: which
crate may import which, which directory may render what, which
permission may invoke which command. **Every rule has an automated
gate enforcing it.** The gate's status (active / warn-only /
pending) is in the rightmost column.

If you contribute code (with or without an AI assistant), read this
document once and refer back to the gate column when you're not
sure whether something is allowed.

Cross-references:

- [`ai-assisted-contributions.md`](ai-assisted-contributions.md) —
  what AI tools commonly get wrong
- [`style-guide.md`](style-guide.md) — code conventions
- [`testing.md`](testing.md) — test strategy
- [`linting.md`](linting.md) — every linter / formatter
- [`../security/threat-model.md`](../security/threat-model.md) —
  adversary model
- [`../security/standards-mapping.md`](../security/standards-mapping.md) —
  ASVS / DASVS / SCVS / SSDF mapping

---

## 1. Backend tier hierarchy (Rust workspace)

Lower-numbered tiers know nothing about higher tiers. **Lower tiers
never depend on higher tiers — including transitively.** The lowest
tiers are pure logic: zero I/O, zero async, zero side effects.

```text
┌──────────────────────────────────────────────────────────────────┐
│  Tier 7   self-contained features                                 │
│           rekindle-dm, rekindle-calls, rekindle-files,            │
│           rekindle-link-preview, rekindle-video                   │
├──────────────────────────────────────────────────────────────────┤
│  Tier 6   pure CRDT governance — zero I/O, zero async             │
│           rekindle-governance                                     │
├──────────────────────────────────────────────────────────────────┤
│  Tier 5   gossip mesh primitives                                  │
│           rekindle-gossip                                         │
├──────────────────────────────────────────────────────────────────┤
│  Tier 4   private route lifecycle, peer cache                     │
│           rekindle-route                                          │
├──────────────────────────────────────────────────────────────────┤
│  Tier 3   wire format + DHT record lifecycle                      │
│           rekindle-codec, rekindle-records                        │
├──────────────────────────────────────────────────────────────────┤
│  Tier 2   sole crypto boundary — Zeroize / ZeroizeOnDrop          │
│           rekindle-secrets                                        │
├──────────────────────────────────────────────────────────────────┤
│  Tier 1   shared IDs, enums, error taxonomy                       │
│           rekindle-types                                          │
└──────────────────────────────────────────────────────────────────┘

Cross-cutting (consumed by whichever frontend needs them):
   rekindle-protocol, rekindle-crypto, rekindle-voice,
   rekindle-game-detect, rekindle-sync, rekindle-utils

Daemon / CLI track:
   rekindle-transport (links veilid-core; ADR 0014 allows only
   rekindle-protocol, rekindle-transport, rekindle-node and, until F1,
   rekindle-desktop, checked transitively by `cargo xtask check-boundaries`),
   rekindle-node; frontends rekindle-client, rekindle-cli (bin `rekindle`),
   rekindle-tui
```

### Backend rules

| # | Rule | Gate | Status |
| --- | ------ | ------ | -------- |
| B1 | Only `rekindle-secrets` may import `ed25519-dalek`, `x25519-dalek`, `aes-gcm`, `chacha20poly1305`, `hkdf` | `cargo xtask check-boundaries` (warn) + `cargo deny [bans]` (pending — blocked by cleanup sweep) | Warn-only, see [§5 in ai-assisted-contributions.md](ai-assisted-contributions.md#5-pending-enforcement-being-rolled-out) |
| B2 | The Veilid boundary is **transitive linkage** ([ADR 0014](../decisions/0014-veilid-boundary-is-transitive.md)): only `rekindle-protocol`, `rekindle-transport`, `rekindle-node` and `rekindle-desktop` (until F1) may link `veilid-core`, directly or through another crate. Wire types come from `rekindle-codec` / `rekindle-types`, never from `rekindle-protocol`. `rekindle-transport` depends on `rekindle-protocol`, never the reverse. | `cargo xtask check-boundaries` (resolved-graph reachability from `cargo metadata`; mutation-tested) | Active (plan C8) |
| B3 | Pure-logic crates carry `#![forbid(unsafe_code)]` | Per-crate `lib.rs` directive | Active for `rekindle-cli`, `rekindle-node`, `rekindle-transport`, `rekindle-calls`, `rekindle-secrets`. Pending: `rekindle-types`, `rekindle-codec`, `rekindle-records`, `rekindle-gossip`, `rekindle-governance`, `rekindle-route`, `rekindle-files`, `rekindle-link-preview`, `rekindle-video`, `rekindle-dm` |
| B4 | `rekindle-governance` has no I/O, no async, no `tokio::*`, no `std::fs`, no `std::net` | Code review + crate `Cargo.toml` excludes runtime deps | Active |
| B5 | Every `#[allow(...)]` (and `#![allow(...)]`) includes `reason = "…"` | Semgrep `rekindle-no-bare-allow` (active on new code via PR diff) + `cargo xtask check-allow-reasons` | Active for new code; existing 35 sites tracked for retrofit (`cargo xtask retrofit-allow-reasons`) |
| B6 | No `dbg!()`, `todo!()`, `unimplemented!()` in shipped code | Workspace lint `dbg_macro = "deny"`, `todo = "deny"`, `unimplemented = "deny"` | Active |
| B7 | No `dead_code` | Workspace lint `dead_code = "deny"` | Active |
| B8 | No `#[allow(dead_code)]` to keep "useful later" helpers | B5 + B7 combined; review-time gate too | Active |
| B9 | `parking_lot::Mutex` / `RwLock` over `std::sync::Mutex` / `RwLock` | `clippy.toml` `disallowed-methods` | Active |
| B10 | The node owns the time. Code reads the `rekindle_utils::Clock` it is given; only `SystemClock` reads the system's, and only where a process starts is one made. No v7 UUIDs. Code the netsim runs also uses `tokio::time`, never `std::time::Instant::now` or `std::thread::sleep` | `cargo xtask check-wall-clock` (syn walk of every crate) + `clippy.toml` `disallowed-methods` | Active |
| B11 | Cap'n Proto generated modules go at the consuming crate's root (`pub mod foo_capnp { include!(…); }`) | Project convention | Review |
| B12 | New dependency must be verified on its registry page (slopsquatting defence) | `cargo deny` (`[advisories]`, `[sources]`) + Semgrep `rekindle-no-suspicious-extern-crate` | Active |
| B13 | DB schema is a single file (`crates/rekindle-db/schema/001_init.sql`); bump `SCHEMA_VERSION` in `crates/rekindle-db/src/open.rs` on change. Queries on shared tables live in `rekindle_db::repo`; SQL and SQLite driver dependencies outside `rekindle-db`, `rekindle-vault`, `rekindle-asql` (plus a shrinking list the E phase empties) fail the gate | Project convention + `cargo xtask check-sqlite` (syn walk + manifest scan) | Active |
| B14 | No legacy compatibility shims (project is pre-release) | Project convention | Review |
| B15 | Pure CRDT logic lives in `rekindle-governance`; async lifecycle (origin / bootstrap / join / segments / apply) lives in `rekindle-governance-runtime`. No I/O in the pure crate. | Code review + per-crate `Cargo.toml` excludes | Active |
| B16 | All on-disk secret material goes through `rekindle-vault` and its typed helpers (`rekindle_vault::typed`). No direct file I/O on secret bytes from any other crate. | Code review + `cargo xtask check-boundaries` | Active |
| B18 | Every domain-separation label (KDF `info`/salt, signature prefix, hash/MAC context, nonce prefix) is a constant in `rekindle-types::domains`, named `rekindle-<purpose>-v<N>`; registry tests reject duplicate labels and labels that prefix one another | `cargo xtask check-domain-literals` + `cargo test -p rekindle-types domains` | Active |
| B19 | Every tracing subscriber writes through `rekindle_utils::log_scrub::ScrubbingMakeWriter`, and every binary installs `log_scrub::install_panic_hook` (or `install_panic_hook_with` around its own formatter); identifiers are never hand-redacted at call sites | `cargo xtask check-log-scrub` (syn walk: every non-test subscriber-building statement names `ScrubbingMakeWriter`; every `src/main.rs` / `src/bin/*.rs` calls the panic hook, itself or in its lib's `run`) | Active |
| B17 | `src-tauri` never uses Tauri's `Emitter` (no `use … Emitter`, no `.emit`/`.emit_to`/`.emit_filter`/`.emit_str*` method call). Every Rust → frontend event is a typed `event_dispatch::WebviewEvent` delivered per window by `event_router` (ADR 0013); every new event gets an `audience()` row. | `cargo xtask check-no-emitter` (syn walk) | Active |
| B20 | Session work spawns through a `rekindle_lifecycle::SessionScope` (desktop `login_scope`, daemon `unlock_scope`, per-community and per-call children), never bare `tokio::spawn` / `tokio::task::spawn` / `tauri::async_runtime::spawn`, so logout, lock and exit stop it. App-lifetime spawns are listed per function, with the reason, in `xtask/src/bare_spawn.rs`; a stale entry fails the gate. | `cargo xtask check-bare-spawn` (syn walk) | Active |
| B21 | The database is reached through `AppState.db` (`rekindle_db::DbHandle::current()`, which returns `NotLoggedIn` when no identity database is open), never as Tauri managed state (`State<'_, Db>`, `state::<Db>()`, `try_state::<Db>()`, `.manage(pool)`). | `cargo xtask check-no-managed-db` (syn walk) | Active |
| B22 | Every Veilid DHT and private-route call has one owner. DHT record calls (`create`/`open`/`close`/`delete_dht_record`, `get`/`set_dht_value`, `inspect_dht_record`, `watch_dht_values`, `cancel_dht_watch`, `transact_dht_records`) run only in the record pool (`rekindle-protocol/src/dht/pool/`). `import_remote_private_route` runs only in `RouteImports`. `new_private_route`, `new_custom_private_route` and `release_private_route` run only in `OwnRoutes` and the relay offer. A remote route is never released (Veilid releases a dead one). Only crates that depend on `veilid-core` are scanned. | `cargo xtask check-veilid-dht-calls` (syn walk over veilid-linked crates) | Active |
| B23 | Every Tauri command registered in `src-tauri/src/invoke.rs` and every `IpcRequest` variant is classified in `rekindle_types::intent::COMMAND_TABLE` as an `IntentKind` (whose class decides the review and proof, ADR 0019) or `None` for a pure read or plumbing call; the table names nothing that does not exist. | `cargo xtask check-intent-table` (syn parse of the three sources) | Active |
| B24 | The isolation hook's command list (`dist-isolation/commands.js`, Tauri's isolation pattern, plan E7.1) is exactly the commands `src-tauri/src/invoke.rs` registers, the plugin commands a capability file grants by name, and Tauri's channel fetch; it is generated by `cargo xtask gen-isolation-commands`, never edited. | `cargo xtask check-isolation-commands` (staleness check in `cargo xtask check`) | Active |
| B25 | Every workspace library and binary compiles under the release profile. `#[cfg(debug_assertions)]` gates only debug tooling (the dev capabilities, the PQXDH bundle, gossip and vault diagnostics, the `REKINDLE_LOG_SCRUB_KEY` / `REKINDLE_ROUTE_BUDGET_CAPACITY` knobs), never an item a release path names; the WebDriver driver is the one member that refuses release, by design. | `cargo xtask check-release` (`cargo check --release --workspace`, minus the driver; test targets stay out because unit tests of the debug knobs name debug-only helpers; in `cargo xtask check`) | Active (REL1) |

### Backend file-size ceiling

| Surface | Hard ceiling |
| --- | --- |
| Any single Rust file | **600 lines** |

The ceiling is unconditional — `cargo xtask check-file-sizes` (run in
CI via `cargo xtask check`) fails on **any** Rust file over 600 lines in
`crates/`, `src-tauri/` (its tests and build support included),
`xtask/` and `contract/`, with
no allowlist or escape hatch. Split along a module seam instead
(directory split with `mod.rs` re-exports, tests to a sibling
`tests.rs`, or newtype-payload conversion for large wire enums). A
deliberate future exception would require editing the check in
`xtask/src/file_sizes.rs` in a reviewed PR.

---

## 2. Frontend tier hierarchy (TypeScript / SolidJS)

```text
┌─────────────────────────────────────────────────────────────────┐
│  src/windows/        composes per-window UI from components     │
├─────────────────────────────────────────────────────────────────┤
│  src/components/     presentation only — no business logic       │
├─────────────────────────────────────────────────────────────────┤
│  src/handlers/       channel listener registration; dispatch     │
│                       to stores at app start; never per-component │
├─────────────────────────────────────────────────────────────────┤
│  src/stores/         reactive signals + IPC calls; no logic       │
├─────────────────────────────────────────────────────────────────┤
│  src/ipc/            typed invoke / listen wrappers (leaf)        │
│  src/utils/          format / time / colour helpers (leaf)        │
│  src/styles/         global Tailwind theme + semantic classes     │
│  src/icons.ts        icon enum (leaf)                              │
└─────────────────────────────────────────────────────────────────┘
```

### Frontend rules

| # | Rule | Gate | Status |
| --- | ------ | ------ | -------- |
| F1 | `src/components/**` may only import from `src/ipc/`, `src/stores/`, `src/utils/`, other `src/components/`, `src/icons.ts` | `dependency-cruiser.cjs` `components-no-handlers` rule | Active |
| F2 | `src/handlers/**` may only import from `src/stores/`, `src/ipc/`, `src/utils/` — never `src/components/` or `src/windows/` | `dependency-cruiser.cjs` `handlers-no-presentation` | Active |
| F3 | `src/stores/**` may only import from `src/ipc/`, `src/utils/`, types — never `src/components/` or `src/windows/` | `dependency-cruiser.cjs` `stores-no-presentation` | Active |
| F4 | `src/ipc/**` is a leaf — no imports from `src/stores/`, `src/handlers/`, `src/components/`, `src/windows/` | `dependency-cruiser.cjs` `ipc-is-leaf` | Active |
| F5 | No direct `@tauri-apps/api` import outside `src/ipc/` | `dependency-cruiser.cjs` `no-tauri-api-outside-ipc` + Biome `noRestrictedImports` | Active |
| F6 | No direct `@tauri-apps/plugin-*` import outside `src/ipc/` (except `plugin-opener` for safe external links) | `dependency-cruiser.cjs` `no-tauri-plugin-outside-ipc` | Active |
| F7 | No `localStorage` / `sessionStorage` access from components / stores | `dependency-cruiser.cjs` `no-direct-storage` | Active |
| F8 | No raw `fetch()` from components / stores / handlers | Semgrep + dep-cruiser `no-raw-fetch` | Active (warn) |
| F9 | No `crypto.subtle.*` calls anywhere in `src/**` | Semgrep `rekindle-no-frontend-crypto-primitives` | Active |
| F10 | No `innerHTML` outside the audited vault-QR site | Semgrep `rekindle-no-inner-html` (active; `nosemgrep` directive on the audited line) | Active |
| F11 | All Tauri IPC via the typed wrappers in `src/ipc/commands.ts` | Semgrep `rekindle-no-raw-tauri-invoke` | Active |
| F12 | Tailwind utilities live in `src/styles/`; components compose semantic class names | Project convention; bulk inline-class detection planned | Warn-only (1 128 existing matches tracked) |
| F13 | No `console.log` of secret-bearing fields | Biome `noConsole` (warns) + Semgrep `rekindle-no-secret-in-log` | Active |
| F14 | Window roots are `display: flex; flex-direction: column;` with one `flex: 1` child | Project convention; checked in the real windows by the real-app suite (`e2e/app/geometry-page.ts` `flexContract`, plan E7.14 S4) | Review |
| F15 | New `innerHTML` exceptions require a `// SAFETY (XSS):` block + audit table entry in [`../security/frontend-rendering.md`](../security/frontend-rendering.md) | Code review + Semgrep | Active |
| F16 | Peer-rendered content (markdown bodies, link previews, custom emoji names, etc.) goes through DOMPurify | Code review; the real-app XSS spec is plan E7.14 S6 (the Playwright suite was retired in S8) | Active for shipped paths; gate doc at [`../security/frontend-rendering.md`](../security/frontend-rendering.md) |
| F17 | Every colour under `src/styles/` is a token: no hex, colour-function or CSS named-colour literal (`white`, `black`, …; `transparent`, `currentColor` and the `forced-colors` system colours are not literals) in any rule; literals live only in the custom-property declarations of `global.css`'s token blocks (`@theme`, and the `:root` rules of `@layer xfire-defaults` and `@layer sec`). The `@layer a11y` overrides read tokens. A hover or raise overlay is `--color-xfire-overlay`, a recess `--color-xfire-shade`, a fill's hover step `--color-xfire-fill-shade` | `cargo xtask check-theme-literals` | Active (plan E7.7.0) |
| F18 | Security surfaces are unskinnable. In each listed component (`IntentDialog`, `DeepLinkConsentDialog`, `AddDeviceModal`, `SafetyNumberPanel`, `VerifiedBadge`) the security-critical elements (the commit controls; the review card with the subject, facts, escalations, undo/notify line and acknowledgement; the key fingerprint; the pairing QR and code; the safety number; the key-trust badges) carry only reserved `.sec-*` classes and use every class the gate lists for that component; the component reads no themeable token and uses no `.form-btn-*`; every rule in any layer that names a `.sec-*` class reads only `--sec-*` tokens; no other component uses a `.sec-*` class; `@layer sec` reads and declares only `--sec-*` tokens, which are declared nowhere else. The dialog chrome stays themeable | `cargo xtask check-sec-surfaces` | Active (plan E7.7.0) |
| F19 | A destructive control in a component that renders a Destructive or Protected intent carries a non-colour cue: a visible verb label (an `aria-hidden` glyph or an `aria-label` alone does not count; D0's reserved app-owned glyph is reserved, as an `src/icons.ts` id the gate then accepts with an `aria-label`, by the first icon-only destructive control, and none exists yet), is never the default (`type="submit"`, `autofocus`), and appears at most once per view; its styling is a static class on an element marked `data-role="destructive"`. A component that commits an intent review is in the gate's list | `cargo xtask check-destructive-controls` | Active (plan E7.7.0, rule D0) |
| F20 | Every selector that colours text with a themeable token declares its ground(s) in `src/styles/regions.toml` (`on = [...]`, a `@theme` token or `<token> N% over <ground>`); no stale entries | `cargo xtask check-declared-grounds` | Active (plan E7.7.0; E7.7.1's validator measures each pair) |
| F21 | Every pair `src/styles/regions.toml` declares reads ≥ 4.5:1 (WCAG 1.4.3), and an entry marked `graphic = true` (the status dots, the presence glyph) ≥ 3:1 (1.4.11), on each base: on the `@theme` defaults (dark), and, for every rule whose text reads a token the light base revalues, on the light base (`:root[data-skin-base="light"]` over the defaults, every `--color-xfire-bg*` ground it leaves unset read as white until E7.7.1 gives it grounds). WCAG 2.x relative luminance, tints composited as `color-mix(in srgb, …)`, every rule that sets the selector's `color` measured. A failing pair is fixed by the minimal Oklab-lightness change to a text role or the tint, recorded in the token defaults of that base | `cargo xtask check-contrast-pairs` | Active (plan E7.7.0a; E7.7.1's validator extends it to every skin) |

### Frontend file-size ceiling

| Surface | Hard ceiling |
| --- | --- |
| Any single `.ts` or `.tsx` file | **600 lines** |

Same unconditional gate as the backend: `cargo xtask check-file-sizes`
fails on any TypeScript file over 600 lines under `src/**` (and CSS
there) or under `e2e/**` (the real-app suite and walk, `.mjs` too), no
allowlist. Test code is held to the same ceiling as the code it tests.
Split into sibling modules (ctx-object factories for hooks, extracted
type/constant modules) rather than growing a file past the ceiling.

---

## 3. Tauri capabilities (ACL)

The `src-tauri/capabilities/*.json` files control which commands each
WebView can call: `default.json` holds window chrome only, and one
`app-*.json` per window family grants app commands and the specific
plugin permissions that window uses. See
[`../security/threat-model.md` §5b W4](../security/threat-model.md)
for the threat-model framing.

| # | Rule | Gate | Status |
| --- | ------ | ------ | -------- |
| T1 | Per-window allow-list (e.g., `chat-*` cannot inherit a `community-*` permission) | `windows: [...]` in each `capabilities/app-*.json`; `tests/capability_policy.rs` | Active |
| T2 | No `core:default`, `core:webview:*` or plugin `*:default` bundles — explicit permissions only | `tests/capability_policy.rs` | Active |
| T2a | A new `#[tauri::command]` goes in `src/invoke.rs` (the ACL manifest is derived from it) plus one grant in the right `app-*.json`; debug-only commands are `#[cfg(debug_assertions)]` and granted from `capabilities-dev/` | `tests/capability_policy.rs` | Active |
| T3 | New permission grants require a `description` update in the same file | Code review (the JSON `description` field is the rationale) | Active |
| T4 | Capabilities file changes require security review on the PR | `CODEOWNERS` (when expanded) | Pending — see [§4](#4-codeowners-and-required-review) below |

---

## 4. CODEOWNERS and required review

The current `.github/CODEOWNERS` assigns the project owner to
everything. The intended mature state is per-tier ownership:

| Path | Reviewer(s) — recommendation |
| ------ | ------------------------------ |
| `crates/rekindle-secrets/**` | crypto reviewer + maintainer |
| `crates/rekindle-governance/**` | CRDT reviewer + maintainer |
| `crates/rekindle-transport/**`, `crates/rekindle-protocol/**` | network/Veilid reviewer |
| `src-tauri/capabilities/**` | security reviewer |
| `src-tauri/tauri.conf.json` | security reviewer |
| `docs/security/**` | security reviewer |
| `.github/workflows/**` | maintainer (workflow security audited via zizmor) |
| `Cargo.toml`, `deny.toml`, `.dependency-cruiser.cjs`, `biome.json`, `clippy.toml`, `rustfmt.toml` | maintainer |

For now (single maintainer), all of these route to the project
owner. As maintainers are added, the file will expand.

---

## 5. Pull-request guardrails

| # | Guardrail | Gate | Status |
| --- | ----------- | ------ | -------- |
| P1 | CI green required before review | GitHub branch protection | Active (org-level setting) |
| P2 | At least one human reviewer | `CODEOWNERS` + branch protection | Active |
| P3 | PR template completed | `.github/PULL_REQUEST_TEMPLATE.md` | Active |
| P4 | Size label applied | `.github/workflows/pr-size.yml` | Active |
| P5 | AI attestation hint on PRs with AI tells but no `Assisted-by:` trailer | `.github/workflows/ai-attestation.yml` | Active (warn-only) |
| P6 | Dep-review on every PR | `.github/workflows/dependency-review.yml` | Active |
| P7 | Lint workflow (Biome / Semgrep / dep-cruiser / file-size / Stylelint / TOML / Markdown / lychee / shellcheck / Nix / typos / gitleaks / Cap'n Proto / Semgrep / actionlint / zizmor) | `.github/workflows/lint.yml` | Active |
| P8 | Audit workflow (cargo-deny / pnpm audit) | `.github/workflows/audit.yml` daily + per-PR | Active |
| P9 | KEV catalog cross-reference (Cargo) | `.github/workflows/kev-check.yml` weekly | Active |
| P10 | WebView CVE check | `.github/workflows/webview-cve-check.yml` weekly | Active |

---

## 6. How to extend the rules

When you encounter a new architectural invariant that should be
enforced, follow this checklist:

1. **Document it in this file** under the appropriate section. Add
   it to the rules table with a row for the rule, the gate, and the
   status (active / warn-only / pending).
2. **Pick the cheapest gate that catches it.** In rough order of
   cheapness:
   - Workspace lint level (`Cargo.toml` `[workspace.lints.*]`).
   - Clippy `disallowed-methods` / `disallowed-types`.
   - Biome `noRestrictedImports`.
   - Semgrep custom rule.
   - Dependency-cruiser `forbidden` rule.
   - cargo-deny `[bans]` / `[sources]`.
   - `xtask` custom check.
   - CI script (`.github/scripts/`).
3. **Land the gate alongside the rule documentation.** A rule
   without a gate is wishful thinking.
4. **Set the status realistically.** If existing code violates the
   rule, mark it warn-only or pending and link to the cleanup-sweep
   tracking issue. Don't break the build to enforce a rule that
   needs a refactor first.

---

## 7. Glossary of gates

| Gate | What it does | Where to add a rule |
| ------ | -------------- | --------------------- |
| **Workspace `[workspace.lints.*]`** | rustc / clippy lints applied to every workspace crate | `Cargo.toml` |
| **`clippy.toml`** | configurable clippy thresholds + disallowed-methods/types | `clippy.toml` |
| **`deny.toml` `[bans]`** | crate / version / wrapper bans | `deny.toml` |
| **`deny.toml` `[sources]`** | registry / git remote allowlist | `deny.toml` |
| **`deny.toml` `[licenses]`** | SPDX license allowlist | `deny.toml` |
| **`biome.json` linter rules** | TS/JS/JSX/JSON style + correctness | `biome.json` |
| **`biome.json` `noRestrictedImports`** | per-package import bans | `biome.json` |
| **`.stylelintrc.json`** | CSS lint, including the Tailwind 4 `@theme` allowlist | `.stylelintrc.json` |
| **`.semgrep.yml` custom rules** | Pattern-based SAST in any language | `.semgrep.yml` |
| **`.dependency-cruiser.cjs` `forbidden`** | TS module-graph rules | `.dependency-cruiser.cjs` |
| **`.lefthook.yml`** | Local pre-commit / pre-push orchestration | `.lefthook.yml` |
| **`xtask`** | Custom Rust-side checks (boundaries, file-sizes, allow-reasons retrofit) | `xtask/src/main.rs` |
| **`.github/workflows/lint.yml`** | CI orchestration of every linter | `.github/workflows/lint.yml` |
| **`.github/workflows/audit.yml`** | CI orchestration of every dep-audit | `.github/workflows/audit.yml` |

When you're not sure which gate is right, ask in the PR — adding
the wrong gate is reversible; not adding a gate at all means the
rule will silently drift.

---

## References

- [`ai-assisted-contributions.md`](ai-assisted-contributions.md)
- [`linting.md`](linting.md)
- [`testing.md`](testing.md)
- [`style-guide.md`](style-guide.md)
- [`release-process.md`](release-process.md)
- [`../security/threat-model.md`](../security/threat-model.md)
- [`../security/standards-mapping.md`](../security/standards-mapping.md)
- [`../security/supply-chain-policy.md`](../security/supply-chain-policy.md)
- [`../architecture/crates.md`](../architecture/crates.md)
- [`../architecture/frontend.md`](../architecture/frontend.md)
- [`../architecture/communities.md`](../architecture/communities.md)
