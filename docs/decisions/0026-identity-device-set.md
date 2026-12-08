# 0026 — An identity has a signed device set and delivers 1:1 frames per device

- **Status** — **Proposed 2026-12-08**. Before acceptance, review publication and discovery under
  concurrent writes, retention limits, the unlock and re-enrolment barrier, and the wire and trust
  review rules against E5.3, E5.4 and ADR 0022.

## Context and problem statement

Two copies of one data root can advertise the same identity with different routes. Unlock publishes
one device's prekey record and routes. Re-enrolment republishes the list with a replacement
device id and prekeys. Route changes update both shared slots. A sender selects the first
prekey entry and resolves one peer route. Either copy can redirect a friend on its next write.
See the [unlock publication], [re-enrolment publication], [route publisher], [prekey picker]
and [route reader].

[ADR 0002] already specifies one ratchet session per friend's device. [ADR 0022] rules 0–6 specify
the governance counterpart for shared-master-secret devices. Q3 applies that design to 1:1 delivery.
Signal Sesame uses a mailbox and session per device and a server that rejects stale fan-out.
Rekindle's friends verify and reconcile the signed state themselves.

## Decision outcome

1. **Publish a signed, grow-only device set.** Each entry binds the identity, device id and
   incarnation, endorsed device root public key, prekey record and one route. The shared identity
   key signs the endorsement and permanent retirements. The endorsed device root key signs its
   entry and route revisions. Both signatures bind their identity and purpose. The device key is
   fresh and lives in the device vault outside identity exports. A new identity endorses
   its first device against the empty set. That device signs its own entry. Ordinary
   linking follows D19 and E5.3's existing-device approval. A seed restore can endorse a fresh
   device after the barrier and user review, including when the sole prior device is lost.
   The shared identity key cannot distinguish a copy or defend against master-secret theft.
   That case requires the identity reset in ADR 0022 rule 0. Jami's account and device signatures
   support this division of signing authority.

   Readers verify and merge entries, revisions and retirements by union. An endorsement names the
   set it extends and its incarnation exceeds those in that set. Concurrent devices can share an
   incarnation number and remain distinct. Evidence with missing dependencies waits for them.
   Retirement excludes the key under every incarnation and applies to every holder. A route refresh
   adds a signed successor for its own entry. Readers use a verified successor of the route they
   know. If two successors fork, hold that device's route pending retirement and re-enrolment.
   A delayed read cannot roll back a known revision or retirement. This adapts ADR 0022 rules
   1–5 and 10 to identity records and replaces profile subkeys 5 and 6 and the mailbox route as
   delivery sources. Publication must preserve concurrent additions for a reader with an empty
   cache. Union in a local cache alone cannot recover an entry lost from shared storage.

2. **Target each effective device.** Apply ADR 0022 rule 6 to the reader's verified identity set.
   An endorsement whose own extended set was full stays inert. Of the remaining unretired keys,
   at most six, including the first device, are effective, ordered by incarnation and then by
   device public key bytes. Concurrent excess entries remain in the union, inert while outside
   that six. Every unretired, effective device is a delivery target. Reachability affects when a
   copy arrives. Each copy uses its target's route and its own session, with first contact
   reading the target entry's prekey record. The [ratchet schema] already keys sessions by local
   owner, peer identity and peer device. Use the real device id for that address and bind the
   incarnation to the session. Apply D23's one-writer stream and cursor to catch-up per sending
   device. A route change wakes catch-up for that device, and retries keep the logical message id
   so partial fan-out does not create duplicate messages. Sent transcripts for the sender's own
   devices follow E5.3. Community routes in [ADR 0011] and ADR 0022 rule 3 serve their community.

3. **Reconcile and show changes before extending trust.** Read and watch the friend's public set.
   Every sealed 1:1 frame authenticates its sending and target device incarnations and the
   recipient set version it was sealed against. Pre-session frames prove possession of the
   endorsed sending key. A version identifies verified set content in canonical order,
   so concurrent views can differ without a clock or global writer. An eligible
   receiver compares that version with its own published view. An authenticated mismatch tells the
   sender to refresh and merge signed evidence. The sender never rolls back or accepts membership
   on a mismatch report alone. Recompute targets before resealing. Make sessions for additions
   after review, stop new sends to retired devices immediately, and hold delayed frames from those
   devices pending E5.4's disposition. WhatsApp's in-chat list consistency check
   supports carrying the version with the message. The [protocol overview] lines 58–111 describe
   the carriers whose authenticated context must bind it.

   Show a persistent change on the friend row and in the conversation. The Host holds a trust
   review identifying the friend, the number of added and retired devices, and whether a device
   was replaced or retired after a conflict, when the evidence says so. Show whether the pinned
   identity changed. Hold new trusted delivery in both directions until the user acknowledges
   the effective set shown. If it changes again, show the new review. Declining keeps delivery
   held and leaves the conversation readable. Route refreshes and replenishment within the same
   prekey record leave device trust intact. This follows ADR 0022 rule 9 and the Host's
   [session-reset review] under [ADR 0019]. While Invisible, a device leaves its published
   entry and prekeys frozen, including at unlock, and gives no stale-view reply. Other devices
   may still publish their own changes. This follows the plan's Invisible decision (rule 26).

4. **A copy re-enrols as a new device.** Extend ADR 0022 rule 4 and [threat model] T7 to the
   identity side, including an identity with no communities. At unlock, check the network view
   and the local record of signed publications before the first write or send. Watch for own-key
   retirements and for publications signed by the device that it did not make. A retirement,
   rollback or clone signal from either scope closes the identity write and 1:1 send gate.
   Hold while required catch-up is incomplete. During re-enrolment review, the device writes
   none of the identity's records and sends no 1:1 frames, including retries and replies.
   Approval starts recovery and retires the old device root key for every holder. Each copy
   replaces its id, device root key, prekey record and keys, route, ratchets and private state.
   Publish the retirement and replacement before normal writes or sends resume. Community
   re-enrolment follows ADR 0022 rules 4 and 7. Jami's archive import supports fresh enrolment.

5. **Cut over in the first E5.3 slice.** Enforce the gate in rule 4 on the old path until the
   per-device entries take over. Delete the one-entry prekey list format, both single-route
   publishers and readers, deterministic-mailbox assumptions and mailbox locators carried solely
   for that route. Replace the sole-device session address. Keep the prekey records and
   ratchet table. E5.3 deletes the paired devices and pending pairings tables and the old
   handshake in favour of its approved rendezvous and device lists. Pre-release records and
   frames get a clean cutover with no migration. Arrival order gives neither copy a shared slot.

6. **Use one device identity with private metadata and community-scoped keys.** E5.3's private
   DeviceList at personal-sync subkey 3 augments the same ids and incarnations with names,
   platforms and private sync metadata. Derive its membership and tombstones from the signed
   public set. It is authoritative for its private fields. A private-only removal has no effect
   on friend delivery. Apply the six-device limit to the same set in own-device settings and
   friend delivery. The root key may link the device to its community keys only inside
   encrypted personal sync. Each community keeps unrelated device keys, owners and member
   records under ADR 0022 rules 1, 3 and 10 and threat model L1. The root key and global id
   never appear in a community record. See [cross-device sync] lines 32–40 and 152–159.

## Consequences

A friend's device count and changes become observable through the public set. Reachability and
presence remain separate. Delivery can require six ciphertexts and independent retries. A valid
view can lag during a partition, and data already sent against that view cannot be recalled.
Friends see and review changes when the signed evidence reaches them. A restored copy can
remain read-only while it waits for catch-up or review.

## Alternatives rejected

- One slot with a newest-writer rule makes copies compete and can redirect first contact to
  copied prekeys. ADR 0022 rule 5 rejects arrival-order priority for the same reason.
- A central roster with authoritative stale-sender rejection requires a server. Signal Sesame
  relies on that server. Rekindle's [protocol overview] lines 3–6 rules it out.
- A mandatory existing-device co-sign for every enrolment strands a lost sole device even with
  the seed. ADR 0022 rule 0 requires that restore to work.

## Open questions

- **Record and subkeys.** A profile-resident set saves a lookup but must fit fixed capacity
  and preserve simultaneous additions. A dedicated record or paged directory needs a profile
  locator, more reads and a discovery rule that survives a lost sole device. Both require a
  publication scheme in which concurrent entries stay discoverable without a cache. The plan
  ledger removes old slots 9 and 10. The [trunk layout] uses 9 for the friend-code inbox,
  with 10 outside the schema. [Data layer] reserves 7. Settle the ledger discrepancy and
  allocate the wire layout in review.
- **Bound retained evidence and reads.** Six limits delivery, while retirements, inert entries
  and route revisions accumulate. A lifetime ceiling caps storage but can exhaust enrolment
  or refresh capacity. Paged evidence or authenticated summaries cost reads and verification.
  Any summary must preserve permanent retirement and detection of conflicting route successors.
- **Barrier evidence.** Platform-bound device storage can reject some copies locally with
  platform-specific recovery costs. Comparing signed publications at unlock and on watches
  works across platforms but can leave an offline device read-only and cannot identify an
  indistinguishable snapshot before divergent evidence exists. Review what evidence is
  sufficient when there are no communities, and how a seed-only restore locates the set.
- **E5.4 revocation.** Set the approval and ordering for ordinary unlink, sync owner and SyncKey
  rotation, call sender-key rotation, and per-device DM session invalidation. Decide whether
  delayed frames from retired sessions are dropped or held with a bounded, visible grace
  period. The former loses in-flight data, and the latter retains old keys. Specify the
  identity reset and its pseudonym consequences for theft separately. Retirement does not
  cascade to endorsed devices or itself trigger community MEK rotation.

## Documents this amends when accepted

- [ADR 0002] lines 101–111 gain per-device database sessions and serverless fan-out in
  place of the vault wording and “No native multi-device” passage.
- [ADR 0022] rule 4 gains the identity-side barrier, public retirement and replacement scope.
- [Data layer] lines 411–460 and the [protocol overview] identity, 1:1 flow, frame and record
  sections gain the new set and lose the two single-route sources and one-entry list.
- [Cross-device sync] lines 32–40, 49–109, 152–159 and 287–291 gain the public membership
  authority, E5.3's new-device QR direction and provisioning without an owner keypair, and the
  E5.4 revocation boundary. D19 and E5.3 distinguish membership from private sync metadata
  and use identity device entries for 1:1 call routing. The wire ledger records the allocation.
- [Threat model] T7 gains the identity gate and corrects ADR 0022's status. I14 describes the
  remaining rollback limits. U4 points to E5.4 for ordinary unlink and identity reset.

[ADR 0002]: 0002-signal-protocol-for-1to1.md
[ADR 0011]: 0011-member-sovereign-records.md
[ADR 0019]: 0019-intentional-actions.md
[ADR 0022]: 0022-device-op-keys.md
[cross-device sync]: ../architecture/sync.md
[data layer]: ../architecture/data-layer.md
[protocol overview]: ../protocol/overview.md
[threat model]: ../security/threat-model.md
[unlock publication]: ../../crates/rekindle-node/src/host/own_records/publication.rs#L19
[re-enrolment publication]: ../../crates/rekindle-node/src/host/own_prekeys.rs#L276
[route publisher]: ../../crates/rekindle-transport/src/broadcast/node/routes.rs#L61
[prekey picker]: ../../crates/rekindle-transport/src/operations/prekeys/pick.rs#L56
[route reader]: ../../crates/rekindle-transport/src/operations/dm/route.rs#L206
[ratchet schema]: ../../crates/rekindle-db/schema/001_init.sql#L1605
[session-reset review]: ../../crates/rekindle-node/src/host/adapters/friends/mod.rs#L462
[trunk layout]: ../../crates/rekindle-types/src/dht_layout_profile.rs#L9
