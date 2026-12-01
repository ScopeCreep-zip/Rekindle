# 0025 — Build with public upstream Veilid and verify shared dependencies

- **Status:** Proposed for the upstream migration
- **Decision date:** 2026-12-01
- **Supersedes on cutover:** [0017](0017-veilid-fork.md)
- **Related:** [0001](0001-veilid-as-transport.md), [0014](0014-veilid-boundary-is-transitive.md), [0021](0021-record-pool-crate.md)

## Decision

Use the published `veilid-core`, `veilid-core-optimized`, and
`veilid-tools` 0.5.8 with upstream source intact. The checked-in reference
binds the public tag and commit to its original lockfile digest.
Compare both Rekindle lockfiles with that reference and require explicit,
reviewed replacements for security fixes or yanked releases. Run the
dependency audit independently on both lockfiles.
[Veilid release and lockfile reference](../../contract/veilid/upstream/README.md)

The existing crate boundaries continue to apply. The isolated contract builds
Veilid with `mock-api`. Veilid 0.5.8 stays at its four-hop cap. Setting a
default depth of two creates two- and four-hop automatic cells. Rekindle
explicitly selects four hops for its app-originated traffic and allocates
three-hop General, Media, and relay-offer receive routes. Veilid matches
ordinary selections by exact depth. It can prefer the route an inbound
call arrived on when sending that call's reply.

The initial three- and five-hop pool stalled in Veilid's
`NeedsSafetyRoutes` stage during public-network testing on macOS. An
isolated stock node with the two- and four-hop pool became ready and
allocated a three-hop receive route on the same machine.

Rekindle keeps its persisted route allocation budget and authenticated
replacement signals. The message port retries once for a local assembly
failure before dispatch, using the same peer route and payload. Operation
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
