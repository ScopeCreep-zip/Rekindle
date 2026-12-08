# How Rekindle uses Veilid

As of trunk on 2026-12-08

## Summary

Rekindle builds the exact, unpatched crates.io release `veilid-core 0.5.8`.
`rekindle-protocol` and `rekindle-desktop` depend on it directly.
`rekindle-transport` and `rekindle-node` link it through the protocol adapter.
Native defaults include `debug-api`. Protocol adds `app-lifecycle`. The separate
contract workspace adds `mock-api`. [Workspace pin][pin] · [Lockfile][lock]

Rekindle uses DHT records for identities, friends, communities and message
chains. Over private routes, `app_message` carries datagrams for DM hints,
receipts, signalling and media. `app_call` carries request/reply exchanges
including DMs, bootstrap, keys and history. [Message adapter][ports]

## What an idle node does

A is an attached, unlocked, online node with ten friends and no communities.
B adds three 20-member, single-segment communities. Assume one device per
member, both DM chains established, healthy routes, negligible latency,
and no open roster, queued sends, fresh durable writes, key changes or due
repairs. Counts are logical operations before replica fanout.

| Operation and interval | A per hour | B per hour |
| --- | ---: | ---: |
| [Profile status][heartbeat], 60 s | 60 sets | 60 sets |
| [Registry heartbeat and scan][poll], 60 s steady, six 5 s ticks after the first | 0 | 180 sets, 180 inspects, up to 3,420 peer gets |
| [Member heartbeat][beat], random 150–450 s | 0 | About 36 sets |
| [Governance sweep][sweep], up to 16 records/community every 60 s, full on reconnect | 0 | Up to 2,880 inspects, reads on change |
| [Prekey reconciliation][prekeys], hourly | 1 inspect, up to 101 gets | Same |
| [Desktop][desktop-inspect] unwatched records, every 60 s | 0 | Up to 60 inspects per tracked unwatched record |
| On-screen non-ring members, every 300 s | 0 | 0 with roster closed, otherwise up to 12 inspects per target |
| [Community warming][warming], 300–360 s after each pass, 0–299 s initial stagger | 0 | About 10.9 passes/community across its record inventory |
| [Own-write checks][republish], 60 s initially, doubling to 30 min for up to 24 h | 0 | 0 |
| Veilid quiet-watch fallback, 30 s doubling to 300 s | About 240 internal inspects if all 20 watches stay quiet at the ceiling | About 456 if all 38 do |

Gets include local reads. Scheduled registry scans duplicate work the
[registry watch][registry-watch] already triggers. Governance sweeps can
also revisit watched records. Friend maintenance and key repair check
every 30 s, friend expiry and retirement every 180 s, and history ads
every 150 s. These checks produce no writes or sends in the idle model.

Each friend accounts for two watches. Each community adds six (registry,
own member record and four ring successors). Veilid push notifications
affect fallback rates. Full 600 s grants with a 30 s renewal window
imply about 6.3 renewals/hour per granting replica. Fresh durable writes
add five scheduled inspections per record in the first hour for an isolated
cohort, then about two per hour at the ceiling.

## Records and routes

| Scope | Records created |
| --- | --- |
| Base identity | Five with one device. Profile DFLT(10), mailbox, friend list and account DFLT(1) each, prekeys DFLT(101). |
| Established friend DM | One local DFLT(1) participant record for the chain head and retire mark, plus message pages. |
| Community | One DFLT(8) member record per device, including a key drop, plus log and message pages. Founding adds a DFLT(1) anchor and SMPL registry (three base records). |
| On demand | Invite secrets and request/reply/code inboxes, join inboxes with 1–100 locator slots, group rendezvous with 65 subkeys, and opt-in personal sync DFLT(16). |

Veilid caps values at 32,768 bytes and records at 1 MiB and 1,024 subkeys.
Per-value ceilings are 4,112 bytes for each of 255 registry slots, 10,381
for each prekey subkey (head plus 100 slots), and 16,131 for rendezvous
values. Single-subkey pages can approach 32 KiB.
[Schema inventory][schemas] · [Value budgets][budgets]

At readiness we request General and Media receive routes, plus relay-offer
routes on demand. Receive routes use three hops. Outgoing safety uses four
with no preferred route. Veilid death events trigger replacement. Rekindle
also replaces General after qualifying 120 s silence or authenticated
traffic evidence and requests missing routes every 30 s. Healthy idle
nodes perform zero periodic app allocations, route writes or probes.
[Route specs][private] · [Watchdog][watchdog] · [Replacement][owner]

## Configuration that differs from the defaults

| Setting | Veilid native default | Rekindle | Reason and 0.5.8 status |
| --- | --- | --- | --- |
| Program and store paths | Caller supplies the name and bundle components, platform store paths | `rekindle` (daemon can set program name), organization `com`, qualifier `rekindle`, explicit app data directory | Supported local app identifier and storage layout. |
| ProtectedStore forced files | Off | On by default | Bypasses the OS keyring. The historical Linux panic is unverified in 0.5.8. |
| UPnP | On | Off by default | Failed mapping renewal can restart networking. The original failure attribution is unconfirmed. |
| DHTV | Enabled | Disabled | Suppresses serving DHT requests while outbound DHT remains available. 0.5.8 has no age gate for DHTV. |
| Remote record count cap | 128 | 65,536 by default | Matches the server default. Both count and byte limits apply when serving. |
| Concurrent DHT network ops | 16 | At most 4 | The core enforces this concurrency limit. |
| Default pool depth | 1 hop | 2 hops | 0.5.8 derives 2/4-hop buckets. Setting four collapses them and stalls readiness. |

Bootstrap, foreground preference (true) and ProtectedStore fallback (off)
match stock defaults. The daemon honours its legacy fallback switch.
[Startup config][config]

## Where we depart from how Veilid is meant to be used

- **Startup purge (status: to be removed).** Both hosts require exact
  success text from `debug("purge routes")` before attach. Veilid already
  drops unresolved saved routes.
  The internal purge clears the app routes and pool and requires
  `debug-api`, also to be removed. [Startup][startup]
- **Private error text (status: to be removed).** We match strings to
  retry reads, opens and allocations, retry sends once before dispatch,
  and invalidate remote routes. Veilid selects routes and exposes typed
  errors with private assembly text. [Send adapter][ports] ·
  [Allocation adapter][private]
- **Timing and replica assumptions (status: to be removed).** We derive
  a 7 s answer wait and set 12 s call and 5 s datagram deadlines. Veilid
  fanouts can exceed nominal 10 s DHT timers. Its 3/5 get/set thresholds
  and 3-match acceptance on set timeout or exhaustion describe internal
  settlement. [Deadlines][deadlines] · [Replica assumptions][republish]
- **Re-send and warming (status: to be removed).** We inspect and resend
  own writes and reopen community records. Veilid rehydrates eligible
  reopens and can resend at equal sequence. Our inspect lacks holder
  counts and can settle differently from a get. [Record pool][warming]
- **Polling and join rereads (status: under review).** Registry, governance
  and desktop sweeps run alongside Veilid watches and fallback inspections.
  Cut back to watches plus a slow backstop. Separately, a join below a
  known log position can try three transactional rereads. Veilid gets
  can settle on older heads and transactions read from their own node
  set. [Join rereads][rereads]
- **Route supervision (status: under review).** We infer failures, probe
  suspect peers, persist a quota (12/day refill, 24 capacity, 84 per
  accounting week), and delay release 14 s for replies. Veilid tests and
  expires routes. Its developer book calls for replacement on route events.
  Cut back to Veilid route events only. [Quota][quota] · [Release][release]
- **Dropped updates (status: to be removed).** Our full 4,096-entry queue
  drops route and watch notifications. Veilid emits the callbacks and
  runs its fallback independently of app queue loss. [Queue][startup]
- **Hop counts (status: within the API; pool setting to be removed).**
  Veilid lets an application choose a depth per route: `SafetySpec` and
  `PrivateSpec` carry `hop_count`, where zero means the configured default,
  and `default_route_hop_count` is a public setting. Three receive and four
  safety hops are our choice inside that. What departs is why we set the
  default to two: to keep our own routes out of Veilid's pool, which leans
  on how the pool matches depths internally. [Safety][safety]
- **Write handling (status: to be removed).** Veilid's `set_dht_value`
  already queues a write for a later flush when the node is offline or the
  fanout fails, and a record report lists the subkeys still to be flushed.
  We switch that off (`allow_offline` false) and hold, replay and verify
  writes ourselves. [Set options][set] · [Verification][writes]
- **DHT storage (status: to become the user's choice).** Disabling the
  storage capability is a documented setting, and Veilid's own chat app
  ships with it off and lets the user turn it on. Ours is off with no
  setting. [Capability config][config]
- **Testing (status: to be moved off the public network).** Veilid ships a
  virtual network for applications (the `virtual-network` feature and its
  VirtualRouter simulator) and documents isolated networks joined by a
  network key. We use neither: our simulator replaces Veilid with our own
  in-memory ports, and our real-app runs use the public bootstrap.

## Testing on the network

Real-app workers start with fresh data roots. A successful
[community-live run][community-test] creates two identities and one
community. That accounts for ten base identity records, three founding
records, one joiner record, plus pages and invites. Each node requests two
receive routes. Suite totals vary by fixture. Teardown stops nodes and removes
local state or keeps failure artifacts. No teardown purges public DHT
records. [Veilid's guidance][dev-network] advises an isolated network, and
the runs have not been moved to one yet.

## Questions for the Veilid developers

None are listed yet. Each of the points above was first written as a
question, and the Veilid source or its documentation answered every one.
A question goes here only after the source has been read and does not
answer it.

[pin]: ../../Cargo.toml#L120
[lock]: ../../Cargo.lock#L10309
[ports]: ../../crates/rekindle-protocol/src/ports.rs#L247
[heartbeat]: ../../crates/rekindle-presence/src/heartbeat.rs#L65
[poll]: ../../crates/rekindle-presence/src/community/spawn.rs#L16
[beat]: ../../crates/rekindle-presence/src/community/beat.rs#L41
[sweep]: ../../crates/rekindle-governance-runtime/src/anti_entropy.rs#L31
[prekeys]: ../../crates/rekindle-node/src/host/adapters/friends/maintenance.rs#L41
[warming]: ../../crates/rekindle-record-pool/src/keepalive.rs#L45
[republish]: ../../crates/rekindle-record-pool/src/republish.rs#L3
[registry-watch]: ../../crates/rekindle-node/src/host/adapters/governance/registry_watch.rs#L38
[desktop-inspect]: ../../src-tauri/src/services/community/inspect.rs#L156
[schemas]: ../../crates/rekindle-records/src/schema.rs#L15
[budgets]: ../../crates/rekindle-records/src/lease/mod.rs#L235
[private]: ../../crates/rekindle-protocol/src/own_routes.rs#L31
[watchdog]: ../../crates/rekindle-transport/src/broadcast/node/routes.rs#L144
[owner]: ../../crates/rekindle-transport/src/liveness/owner.rs#L22
[config]: ../../crates/rekindle-protocol/src/veilid_config.rs#L35
[startup]: ../../crates/rekindle-protocol/src/node.rs#L131
[deadlines]: ../../crates/rekindle-transport/src/broadcast/deadline.rs#L58
[rereads]: ../../crates/rekindle-records/src/chain/reaching.rs#L7
[quota]: ../../crates/rekindle-route/src/budget.rs#L37
[release]: ../../crates/rekindle-route/src/retired_routes.rs#L57
[safety]: ../../crates/rekindle-protocol/src/dht/backend.rs#L24
[set]: ../../crates/rekindle-protocol/src/dht/backend.rs#L251
[writes]: ../../crates/rekindle-record-pool/src/io.rs#L270
[dev-network]: https://gitlab.com/veilid/veilid/-/blob/v0.5.8/dev-setup/dev-network-setup.md
[community-test]: ../../e2e/app/specs/peers/community-live.e2e.ts#L154
