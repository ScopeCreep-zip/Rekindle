# 0025 — Use stock veilid-core 0.5.8 at exact lock parity

- **Status:** Proposed for the upstream migration
- **Decision date:** 2026-12-01
- **Supersedes on cutover:** [0017](0017-veilid-fork.md)
- **Related:** [0001](0001-veilid-as-transport.md), [0014](0014-veilid-boundary-is-transitive.md), [0021](0021-record-pool-crate.md)

## Decision

Use the published `veilid-core`, `veilid-core-optimized`, and
`veilid-tools` 0.5.8 with upstream source intact. The checked-in reference
binds the registry archive to the digest of its packaged lock. Both Rekindle
lockfiles must preserve the versions, sources and checksums of the
packages resolved through Veilid. Advisories on locked versions are
handled in `deny.toml` with reachability analysis. Run the dependency
audit independently on both lockfiles.
[Veilid release and lockfile reference](../../contract/veilid/upstream/README.md)

Rekindle declares the newest stable registry releases for its Rust and
JavaScript packages. Independent release lines can coexist with Veilid
and Tauri. A hold requires an incompatible public API type, an exclusive
native-library link, or Cargo unification that would displace a packaged
Veilid version or violate Tauri 2.13's requirements. Tauri's Rust, API,
and CLI releases use the same release line. The toolchain tracks stable
Rust while the stock Veilid and Tauri gates pass.

The [hold table](../contributor/dependency-audit.md#dependency-holds)
records each retained version and the actual dependency edge. The
offline freshness gate uses the local registry caches and a checked-in
registry snapshot. Veilid parity checks the resolved Veilid edges in
each workspace.

The contract enables `mock-api` in its separate workspace. Production
sets Veilid's default safety depth to its fixed cap of four. All ordinary
safety selections have that depth. General, Media and relay-offer receive
routes have three hops. Veilid's exact hop predicate excludes those
routes from ordinary four-hop selections even when a peer-info change
clears their published flag. An inbound call can reply through the
receive route on which it arrived.

The packaged lock resolves yanked ChaCha20 0.10.1. Rekindle builds its
software backend on x86 and x86_64 and checks that selection in xtask.
Linux process entry caps the soft file-descriptor limit at 1024 before
vendored libdbus opens any file descriptors. The published libdbus
package stays intact.

Rekindle keeps its persisted route allocation budget and authenticated
replacement signals. The message port retries once for a local assembly
failure before dispatch, using the same peer route and payload. Retired receive routes drain for twice
Veilid’s seven-second answer wait. Operation
timeouts retain the existing receipt and recovery behavior. DHT leases,
settled outcomes, and durable writes remain owned by the record pool.

## Cutover

The pre-release 168-to-169 layout reset removes prior local identities,
vaults, offline data, and Veilid route storage on startup. User configuration
survives. The previous config allowed inbound depths of two and four.
Removing the prior route store prevents those allocations from entering
the new automatic safety cells.

Require the dependency parity gate, both audits, and the stock mock contract,
simulator, and native routing checks before activating the production pin.
The native checks cover peer-info changes, route replacement during calls
and DHT requests, detach and reattach, and the General, Media and relay-offer
paths. Record the app and library revisions with the results.
