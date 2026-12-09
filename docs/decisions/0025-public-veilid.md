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

One exception: a crate in Veilid's graph may resolve to a newer release
than the packaged lock when that release fixes a RustSec advisory, lies
inside the packaged version's semver range, and is recorded in
[`security-deviations.toml`](../../contract/veilid/security-deviations.toml)
with its advisory ids and a review-by date. A library's `Cargo.lock` does
not bind its dependents, Veilid's manifest accepts the patch release, and
RustSec's remedy is the upgrade; a possibly peer-reachable crash is not kept
for the sake of parity. The parity check fails on an entry without an
advisory id, outside that range, no longer resolved, overtaken by the
packaged lock, or past its review date. The first entry is serde_json
1.0.151 → 1.0.157 for RUSTSEC-2026-0649 and RUSTSEC-2026-0650.

The shared [startup builder](../../crates/rekindle-protocol/src/veilid_config.rs#L26)
sets `default_route_hop_count` to two for Veilid's internal pool. Stock
0.5.8 derives safe and unsafe depths of two and four
(`route_spec_store/mod.rs:135–142`). A four-hop default collapses both depths
to four. The ordered-route counter's `if/else if` then credits only the safe
bucket, preventing first readiness, which needs two routes in each bucket
(`controller/private_route_management.rs:42–64`, `controller/state.rs:73–82`).

Rekindle originates calls, messages and DHT
operations using [explicit four-hop safety](../../crates/rekindle-protocol/src/dht/backend.rs#L24),
above the three-hop anonymity floor. The [record adapter](../../crates/rekindle-protocol/src/dht/backend.rs#L220)
uses that selection for record opens and creates. Veilid selects the safety
route for each operation. When a matching pooled route is available, selection
returns it before taking the allocation lock (`route_select.rs:155–178`).
Stock Veilid retains the selection on the record for reads, writes, watches,
inspect and rehydration
(`veilid_api/routing_context.rs:477,544`,
`storage_manager/open_record.rs:158,202`, `storage_manager/get_value.rs:152`, `storage_manager/set_value.rs:202`,
`storage_manager/inspect_record.rs:217`,
`storage_manager/watch_value.rs:308`, `storage_manager/rehydrate.rs:145–166`).
General, Media and relay-offer receive routes use [explicit three-hop specs](../../crates/rekindle-protocol/src/own_routes.rs#L29).
Exact hop matching excludes them from ordinary four-hop selections even
after a peer-info change clears their published flag
(`route_select.rs:308–319`, `route_spec_store_cache.rs:433–441`). An inbound
call can reply through the route it arrived on (`route_validate.rs:43–50`).

Import is local (`veilid_api/api.rs:870–887`). One failed remote route test can
evict the import (`routing_table/tasks/ping_validator.rs:684–752`). Rekindle keeps the
publication and re-imports it for the next send. Veilid's internal pool tests
and remote-route maintenance can use the two-hop pool default
(`route_spec_store/route_test.rs:345–373`). The production context
constructor is tested with the two-hop config, and the Veilid call boundary
gate rejects other constructors and default-safety overrides.

The contract's separate `mock-api` workspace reports ready immediately
at attach (`veilid_api/api.rs:406–418`). Rekindle's netsim models attachment
and route health without running Veilid's readiness controller. Observing
that controller transition with the corrected config requires a native
Veilid network run with real peer and route tests.

The packaged lock resolves yanked ChaCha20 0.10.1. Rekindle builds its
software backend on x86 and x86_64 and checks that selection in xtask.
Linux process entry caps the soft file-descriptor limit at 1024 before
vendored libdbus opens any file descriptors. The published libdbus
package stays intact.

Rekindle keeps its persisted route allocation budget and authenticated
replacement signals. The bounded message port retries `NoConnection` once
after locally re-importing the same blob. A route-target `Internal` or
`InvalidTarget` fails the dispatch and clears the cached id for the next send.
Retryable dispatch failures can refresh the peer's publication at the existing
DHT read pace. Retired receive routes drain for twice Veilid’s seven-second
answer wait. DHT leases,
settled outcomes, and durable writes remain owned by the record pool.

## Cutover

The pre-release 168-to-169 layout reset removes prior local identities,
vaults, offline data, and Veilid route storage on startup. User configuration
survives. The previous config allowed inbound depths of two and four.
Removing the prior route store prevents those allocations from entering
the new automatic safety cells.

Require the dependency parity gate, both audits, and the stock mock contract,
simulator, and native routing checks before activating the production pin.
The native checks cover PublicInternet readiness, peer-info changes, route replacement during calls
and DHT requests, detach and reattach, and the General, Media and relay-offer
paths. Record the app and library revisions with the results.
