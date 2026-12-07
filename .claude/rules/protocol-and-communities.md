---
paths:
  - "crates/rekindle-protocol/**"
  - "crates/rekindle-transport/**"
  - "crates/rekindle-node/**"
  - "crates/rekindle-record-pool/**"
  - "crates/rekindle-route/**"
  - "crates/rekindle-outbox/**"
  - "crates/rekindle-sync/**"
  - "crates/rekindle-governance*/**"
  - "crates/rekindle-mek-rotation/**"
  - "crates/rekindle-crypto/**"
  - "crates/rekindle-calls/**"
  - "crates/rekindle-voice/**"
  - "crates/rekindle-netsim/**"
  - "schemas/**"
---

# Protocol and communities

Read the owning ADR and `docs/protocol/overview.md` before changing behaviour here. The points below are
the rulings that are easy to get wrong.

- No coordinator and no privileged node. Community state is a member-sovereign record per member plus
  one immutable anchor (ADR 0011); governance is an op DAG signed by per-community device keys
  (ADR 0022); readers validate permissions.
- Channel text keys are MEK with a rotator (ADR 0012); a rotation after a removal is a write-once
  ballot confirmed by a strict majority (ADR 0018).
- Call media uses sender-owned keys (ADR 0016), never the MEK. One Rust media engine (ADR 0015).
- 1:1 and group DMs: PQXDH and Double Ratchet from the Signal specifications.
- The record pool's logic is Veilid-free and runs over `DhtBackend`, so the netsim runs production code
  (ADR 0021). The netsim must simulate Veilid faithfully; never special-case production code for it.
- No app-level polling of watched records. Presence and delivery ride watches, beats and outbox
  streams.
- Route hop counts and write-retry budgets are constants in `rekindle-types/src/config/`; read them
  there, and read Veilid's source before assuming how it treats them.
- Durable writes report a typed outcome; a caller never treats a local copy as a confirmed landing.
- Mobile keeps the Host in-process (ADR 0023).
