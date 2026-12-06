---
paths:
  - "crates/**"
  - "src-tauri/**"
  - "xtask/**"
  - "Cargo.toml"
---

# Rust and storage

- `SCHEMA_VERSION` is in `crates/rekindle-db/src/open.rs`. Bump it whenever `schema/001_init.sql` changes.
  On a mismatch the database tables, the `rekindle-vault` files and Veilid's storage are all wiped; the
  three stores must stay in step.
- No legacy compatibility: drop replaced columns and code paths; the app is pre-release.
- Get the database with `state.db.current()` (`rekindle_db::DbHandle`), which answers `NotLoggedIn` when
  locked. Use `db_helpers::{db_call, db_fire}` for access and `state_helpers` for read-only state.
- rusqlite follows the version veilid-core's own dependency graph resolves (bundled SQLCipher wins
  feature unification). Our own dependencies stay current; Veilid's resolved graph stays at its lock.
- `parking_lot` guards are `!Send`: clone data out before an `.await`.
- `RoutingContext` and `VeilidAPI` are `Arc`-based and `Clone`: clone them from the node handle before
  async DHT or routing calls.
- `cpal::Stream` is `!Send` on macOS: audio streams live on dedicated threads and talk over channels.
- Cap'n Proto generated modules go at the crate root (`pub mod foo_capnp { include!(...) }`).
- `src-tauri/src/lib.rs` needs `#![recursion_limit = "512"]` for veilid-core's nested future types.
- The root `Cargo.toml` profile overrides for `argon2` and `veilid-core-optimized` (opt-level 3) stay:
  without them unlock and Veilid's hot paths are slow in dev builds.
- File-size and complexity lints are fixed by splitting by topic, with explicit imports, never silenced.
