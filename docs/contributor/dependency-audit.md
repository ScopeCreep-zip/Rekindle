# Dependency Audit Process

This document is the manual / quarterly counterpart to the automated
checks running in CI. CI catches the high-confidence cases (RustSec
advisory in a dep, license violation, Dependabot bump, KEV match);
the periodic audit catches the cases that need a human eye —
soft-deprecation of an upstream, a maintainer becoming inactive, a
dep we should be replacing for principled reasons.

The cadence is **quarterly**, run by the project maintainer (or
delegated) on the first Monday of the quarter.


## Declared dependency freshness

Use the newest stable, non-yanked crates.io release for each dependency
declared by Rekindle, including the contract, xtask, and the vendored
WebDriver manifest. Use the npm `latest` release for JavaScript
dependencies and dev dependencies. The Tauri Rust crate, API, and CLI
track the same release line. Preserve the stock Veilid 0.5.8 graph and
Tauri 2.13's requirements. Compatible independent release lines can
coexist. Keep an older version only when its type crosses a required
public API, a native library can be linked only once, or Cargo
unifies the upgrade with a locked Veilid or Tauri dependency.

`cargo xtask check-dependency-freshness` is part of `cargo xtask check`.
It checks the resolved versions of crates.io dependencies from both
Cargo workspaces and the minimum versions declared in `package.json`.
`pnpm install --frozen-lockfile` checks that the JavaScript lockfile
satisfies those declarations. The freshness check runs without registry
requests and uses the newest release it knows from the default local
Cargo sparse index cache, the pnpm 10 npm metadata cache, and
[`dependency-versions.toml`](../../dependency-versions.toml). A cold
cache uses the dated snapshot. A newly declared package needs an index
entry in the cache or a snapshot entry. Update the snapshot after
checking current registries and record any compatibility change in the
hold table. Use `cargo update --dry-run --verbose` and `pnpm outdated`
to refresh local registry information before auditing. An offline check
can only see releases observed by a prior registry fetch.

### Dependency holds

| Registry package | Retained | Latest observed | Compatibility cause |
| --- | --- | --- | --- |
| `argon2` | 0.6.0-rc.8 | 0.6.0 | Veilid core optimized 0.5.8 and Rekindle share the 0.6 release line. Veilid packages 0.6.0-rc.8. |
| `bitflags` | 2.13.1 | 2.13.2 | Veilid resolves security-framework 3.7.0 and nix 0.31.3 against the shared bitflags 2 release line. |
| `blake2` | 0.11.0-rc.6 | 0.11.0 | Veilid core optimized 0.5.8 and Rekindle share the 0.11 release line. Veilid packages 0.11.0-rc.6. |
| `blake3` | 1.8.7 | 1.8.9 | Veilid core optimized 0.5.8 uses the shared blake3 1 release line. |
| `bytes` | 1.12.1 | 1.12.2 | Veilid tokio 1.53.3 uses the shared bytes 1 release line. |
| `chacha20` | 0.10.1 | 0.10.2 | Veilid core optimized 0.5.8 uses the shared chacha20 0.10 release line. Cargo cannot split 0.10.1 and 0.10.2. |
| `clap` | 4.6.6 | 4.6.10 | Veilid core 0.5.8 uses the shared clap 4 release line. |
| `crossbeam-channel` | 0.5.16 | 0.5.17 | Veilid async-sqlite 0.5.7 uses the shared crossbeam-channel 0.5 release line. |
| `curve25519-dalek` | 5.0.0 | 5.1.0 | Veilid core optimized 0.5.8 uses the shared curve25519-dalek 5 release line. |
| `notify-rust` | 4.18.2 | 4.19.0 | notify-rust 4.19.0 enables zbus 6 on non-macOS Unix. Its proxy feature requires bitflags ^2.13.2, which replaces Veilid bitflags 2.13.1. |
| `objc2` | 0.6.4 | 0.6.5 | Veilid tools 0.5.8 uses the shared objc2 0.6 release line, which links the Objective-C runtime. |
| `regex` | 1.13.1 | 1.13.2 | Veilid validator 0.20.0 uses the shared regex 1 release line. |
| `rusqlite` | 0.39.0 | 0.43.0 | rusqlite 0.43.0 requires libsqlite3-sys ^0.40.0. Veilid async-sqlite 0.5.7 uses rusqlite 0.39.0 and libsqlite3-sys 0.37.0. Both native bindings declare links = "sqlite3". |
| `rustls` | 0.23.43 | 0.23.48 | Veilid futures-rustls 0.26.0 uses the shared rustls 0.23 release line. |
| `serde_json` | 1.0.151 | 1.0.154 | Veilid core 0.5.8 uses the shared serde_json 1 release line. |
| `sha2` | 0.11.0 | 0.11.3 | Veilid core 0.5.8 uses the shared sha2 0.11 release line. |
| `syn` | 3.0.4 | 3.0.10 | Veilid async-trait 0.1.92 uses the shared syn 3 release line. Rekindle xtask now also uses syn 3. |
| `thiserror` | 2.0.20 | 2.0.21 | Veilid core 0.5.8 uses the shared thiserror 2 release line. |
| `tokio` | 1.53.3 | 1.54.1 | Veilid core 0.5.8 uses the shared tokio 1 release line. |
| `tokio-util` | 0.7.19 | 0.7.20 | Veilid tools 0.5.8 uses the shared tokio-util 0.7 release line. |
| `walkdir` | 2.5.0 | 2.5.1 | Veilid jni 0.22.4 uses the shared walkdir 2 release line. |
| `windows` | 0.62.2 | 0.101.0 | Tauri 2.13.0 returns a Windows 0.62.2 `HWND`, which goes directly into the Win32 region functions. |
| `zbus` | 5.19.0 | 6.6.0 | The GlobalShortcuts portal needs the zbus proxy feature. zbus 6.6.0 requires bitflags ^2.13.2 with that feature, and Cargo replaces the shared Veilid bitflags 2.13.1. |
| `zeroize` | 1.9.0 | 1.9.2 | Veilid core 0.5.8 uses the shared zeroize 1 release line. |

## Pre-audit checklist

Before starting, make sure:

- [ ] CI on `main` is green (`cargo test --workspace`, `cargo clippy
  --workspace -- -D warnings`, `cargo fmt --all -- --check`).
- [ ] `cargo deny check` from the most recent
  scheduled `audit.yml` run are green (or known issues are tracked).
- [ ] No open issues tagged `security`, `kev`, or `dependency` are
  unresolved.

## Audit steps

### 1. Run the automated checks locally

```sh
# Rust
cargo deny check   # also run by `cargo xtask check` (check-supply-chain)

# JavaScript
pnpm audit --prod --audit-level high

# cargo-vet (manual audits)
cargo vet check

# Outdated crates
cargo install cargo-outdated --locked
cargo outdated --workspace
(cd contract/veilid && cargo outdated --workspace)
pnpm outdated --recursive
cargo xtask check-dependency-freshness
```

Compare results against the most recent CI run. Anything new since
last quarter should be triaged in this audit.

### 2. CISA KEV catalog cross-reference

Even though `kev-check.yml` runs weekly, do a manual cross-reference
once a quarter as a defence-in-depth check:

```sh
# Pull the current KEV catalog
curl -fsSL \
  -o /tmp/kev.csv \
  https://www.cisa.gov/sites/default/files/csv/known_exploited_vulnerabilities.csv

# Extract our CVE-format aliases from cargo-audit JSON
cargo audit --json > /tmp/audit.json
jq -r '.vulnerabilities.list[].advisory.aliases[]?' /tmp/audit.json \
  | grep -E '^CVE-[0-9]{4}-[0-9]+$' \
  | sort -u > /tmp/our-cves.txt

# Compare
tail -n +2 /tmp/kev.csv | cut -d, -f1 | sort -u > /tmp/kev-cves.txt
comm -12 /tmp/our-cves.txt /tmp/kev-cves.txt
```

Any output is a P1 issue per
[`../security/incident-response.md`](../security/incident-response.md).

### 3. Outdated dep review

Review the outdated dependency results for both Cargo workspaces and
JavaScript. Update each declaration and adapt the code for any API
changes. Use `cargo tree --duplicates` to review new transitive
dependencies and run `cargo xtask check-veilid-parity` after resolving
the lockfiles. When a compatibility conflict requires a hold, record the
retained version and exact conflict in `dependency-versions.toml` and
the table above.

### 4. Maintainer-activity check

For each direct dependency that handles cryptographic key material
(see the list in [`../security/crypto-primitives.md`](../security/crypto-primitives.md)):

- Visit the upstream repository.
- Check: last release (within 12 months?), last commit (within 6
  months?), open advisories on RustSec / GitHub Advisory Database,
  any maintainer-departure notices.
- Document any concerns in the audit log (§6 below).

### 5. License audit

```sh
cargo deny check licenses
```

Verify the result matches expectations. New licenses introduced in
the dep graph since last quarter need explicit allowlist entries in
[`../../deny.toml`](../../deny.toml) — or a different dep choice.

### 6. Audit log

Maintain a running log at `/audit-logs/YYYY-QN.md` (not yet
created — first quarter post-1.0 starts the log). Each entry:

```text
## YYYY-QN audit — YYYY-MM-DD

Auditor: <handle>

### Findings
- (none) — or per-finding bullet

### Actions taken
- bumped X to vY
- opened issue #N for Z
- documented concern about W

### Notes
Anything noteworthy for the next auditor.
```

The audit log feeds the annual
[`../security/transparency-report-template.md`](../security/transparency-report-template.md).

### 7. Update SBOM

If any dep was bumped, regenerate the SBOM locally and verify it
parses:

```sh
cargo install cargo-cyclonedx --locked
cargo cyclonedx --format json --override-filename rekindle-cargo-sbom
```

Upload the SBOM to the next release; the
[`/.github/workflows/sbom.yml`](../../.github/workflows/sbom.yml)
workflow will do this automatically on tag push.

### 8. Cross-check `deny.toml` against `Cargo.toml`

Make sure the `[sources]` allowlist in `deny.toml` matches the actual
`git = "..."` entries in `Cargo.toml`. If a git source has been
removed (we replaced a git dep with a crates.io release), remove the
allowlist entry. If a git source has been added, add the allowlist
entry — `cargo deny check sources` will fail otherwise.

## Quick reference: when to act outside the quarterly cycle

| Trigger | Action |
| --------- | -------- |
| `audit.yml` fails on `main` | Out-of-cycle audit immediately. Fix in private branch if RCE / key compromise. |
| `kev-check.yml` opens an issue | P1 incident per [`../security/incident-response.md`](../security/incident-response.md). |
| `dependency-review.yml` blocks a PR | Block the PR until resolved — usually the contributor needs to bump or remove the offending dep. |
| Dependabot opens a security-tagged PR | Review and merge promptly. The grouped-security PR aggregates these. |
| Major upstream-project announcement (Veilid, Signal, Tauri) | Read the announcement, audit our use of the relevant feature, document in the next audit log. |

## Tools install reference

```sh
cargo install cargo-audit --locked
cargo install cargo-deny --locked
cargo install cargo-vet --locked
cargo install cargo-outdated --locked
cargo install cargo-cyclonedx --locked
cargo install cargo-tree     # may already be in cargo
```

## References

- [`../security/supply-chain-policy.md`](../security/supply-chain-policy.md)
- [`../security/incident-response.md`](../security/incident-response.md)
- [`../../deny.toml`](../../deny.toml)
- [`../../supply-chain/`](../../supply-chain/) — cargo-vet config
- [`../../.github/workflows/audit.yml`](../../.github/workflows/audit.yml)
- [`../../.github/workflows/kev-check.yml`](../../.github/workflows/kev-check.yml)
- [`../../.github/workflows/dependency-review.yml`](../../.github/workflows/dependency-review.yml)
- [RustSec Advisory DB](https://rustsec.org/)
- [CISA KEV catalog](https://www.cisa.gov/known-exploited-vulnerabilities-catalog)
