# Privacy Properties

This document maps the boundary between **what Veilid provides**,
**what Rekindle adds**, and **what is not protected**. Read alongside
[`overview.md`](overview.md) (encryption layer stack),
[`threat-model.md`](threat-model.md) (adversary model), and
[`crypto-primitives.md`](crypto-primitives.md).

## What "private" means here

Privacy is decomposed into the dimensions an adversary might want to
correlate. We use the LINDDUN privacy taxonomy informally:

- **Linkability** — can two events be tied to the same actor?
- **Identifiability** — can an actor be tied to a real-world person?
- **Detectability** — can an event be detected as Rekindle traffic?
- **Disclosure** — can content be read by the wrong party?
- **Awareness** — does the user know what is being shared?

Each property below is graded **what Veilid gives**, **what we add**,
and **what we do not promise**. Properties marked *open* are tracked
in [`../roadmap.md`](../roadmap.md).

## 1. What Veilid provides

### 1.1 Hop-by-hop transport encryption

Veilid encrypts every packet between adjacent network nodes with
XChaCha20-Poly1305. A passive observer of the wire sees only Veilid
ciphertext.

**Caveat:** this is **hop-by-hop**, not end-to-end. Each Veilid relay
in the path decrypts and re-encrypts. A relay node sees plaintext at
the Veilid layer. Rekindle therefore does **not** rely on Veilid
transport for content confidentiality — it is the outermost shell of
defense in depth, and the application-layer ciphertext (Signal / MEK /
FEK) is what actually protects content.

### 1.2 Sender anonymity (safety routes)

`SafetySelection::Safe(SafetySpec { hop_count, … })` builds a
multi-hop forward route. Each hop along the route knows only the
adjacent nodes — no single intermediate node knows both the sender's
identity and the destination. This is Tor-style sender anonymity built
into Veilid.

| Hop count | Latency | Anonymity | Used by Rekindle |
| ----------- | --------- | ----------- | ------------------ |
| 0 (`Unsafe`) | ~50 ms | None — sender's node id visible to the first relay | **Never** (also gated behind veilid-core's `footgun` feature, which we do not enable) |
| 1 | ~100 ms | One relay links both ends — not real anonymity | No |
| 2 | ~150 ms | No single node knows both ends | Veilid's own automatic pool |
| 3 (`ANONYMITY_HOP_FLOOR`) | ~200 ms | Strong — Tor-class | App receive routes |
| 4 (`MAX_ROUTE_HOP_COUNT`) | Network-dependent | Above the three-hop floor | App-originated safety routes |

Rekindle requests four hops from Veilid's `SafetySelection::Safe` pool
for each type of app-originated traffic, including voice and video. Voice
uses `LowLatency` stability at the same depth. For a reply to an
incoming private-routed call, Veilid derives its safety selection from
the route the call arrived on.

### 1.3 Receiver anonymity (private routes)

A node creates a `private_route` and publishes the route blob. Anyone
holding the blob can send to the route without learning the
originator's node identity from the blob itself. What protects the
receiver is the route's **depth**:

- The blob carries the entry hop's full PeerInfo (node ids and dial
  info, i.e. its IP addresses) in the clear, and the hop adjacent to
  the owner connects to it directly and knows it is the last hop
  (`~/veilid` `route_assemble.rs:199-216`, `privacy.rs:94-96`,
  `rpc_route.rs:97, 395-397`).
- At **1 hop** those are the same node: every caller holding our blob
  can name the one node that knows our IP. This is Tor's
  "NonAnonymous" single-onion configuration.
- At **3 hops** the blob names only the entry, which is separated from
  the relay adjacent to the owner.

General, Media, and relay-offer routes each request three hops through
`PrivateSpec.hop_count`. Veilid matches hop depth exactly for ordinary
safety selection. A receive route stays outside the two- and four-hop
cells when Veilid clears its publication flag. Rekindle limits how often a
route can be replaced through the persisted new-route budget (threat
model L2). These routes can share relay nodes.

Routes expire (~120 s of inactivity); the presence service periodically
refreshes route blobs in the registry, which doubles as a liveness
signal.

### 1.4 NAT traversal without third-party servers (VICE)

Veilid Internet Connectivity Establishment handles symmetric NAT
detection, UDP hole-punching, relay fallback through the network's
relay node population, and protocol negotiation. **Rekindle deploys no
STUN, TURN, or relay servers.** All connectivity is via Veilid's
existing relay node population — every Rekindle instance contributes
relay capacity to the pool by default, and benefits from it
reciprocally.

### 1.5 No anonymous DHT writes

Every DHT write is **signed** by the writer's keypair. There is no
"write to this DHT key from nowhere" — the DHT enforces writer
authorisation at the schema layer. This is why we can run SMPL records
with `o_cnt: 0` and still know which subkey came from which member.

### 1.6 What Veilid does NOT do

- **End-to-end content encryption.** Veilid relay nodes decrypt and
  re-encrypt; we add Signal / MEK / FEK on top.
- **At-rest encryption of DHT values.** DHT replicas store ciphertext
  only because we encrypt before writing. Without our application
  encryption, the DHT would store plaintext.
- **Group messaging primitive.** Veilid has no built-in multicast or
  group abstraction. Rekindle's three-path delivery + gossip mesh +
  CRDT merge fills this gap.

## 2. What Rekindle adds

### 2.1 Pseudonym unlinkability across communities

Each community produces a different Ed25519 pseudonym derived via
HKDF(`master_secret`, `community_id`). Two communities yield
cryptographically unrelated pseudonyms: an attacker who compromises
one community's member list cannot link those identities to any other
community's member list.

**Caveat.** A user who voluntarily reveals "I am `pseudA` in
community A and `pseudB` in community B" provides the linkage
themselves. Rekindle provides no implicit linkage and does not offer
features (OAuth2, connected accounts, server discovery directories)
that would create one.

### 2.2 End-to-end content encryption

Every byte of user content is encrypted by Rekindle before it touches
the DHT or `app_message` transport:

- 1:1 friend messages → Signal Protocol per-message keys
- Group DM messages → a random group MEK wrapped per recipient in the
  `GroupDmInvite` and stepped forward by HKDF (plan E2.6 replaces it
  with sender-owned keys)
- Community channel messages → per-channel MEK
- File chunks → per-file FEK (wrapped under channel MEK)
- Voice and video frames → sender-owned SFrame keys (RFC 9605 §5.1,
  ADR 0016): each participant's own random key, delivered pairwise;
  DM calls use a fresh ephemeral X25519 per call. Call media is never
  under a channel MEK.
- Cross-device sync subkeys → per-subkey HKDF-derived key

Layer 4 in the stack — see [`overview.md`](overview.md).

### Group rendezvous metadata (plan decision 67)

A group's rendezvous record is readable by anyone who learns its key, and
the key travels only in the members' invites. What it shows: which rows
hold a value (that member `i` made a first contact to member `j`), each
value's size and seq, and when it changed; the values are PreKeyInit
datagrams, encrypted to their one recipient. Slots, not identities, name
the rows: mapping a slot to a member needs the creator's signed plan, held
by the members only. Every write is signed by the row's one-time writer,
never an identity key, and reaches the DHT over our safety route. A member
can write only its own row; the creator (who minted the writers) and a
departed member (whose writer a newcomer may reuse) can junk-write a row,
which denies the durable path but forges nothing (the receiver opens only
a PreKeyInit from the member the plan gives that row; threat model D9).

### 2.3 Forward secrecy

- **1:1 messaging:** the spec Double Ratchet (DR rev. 4), seeded by a
  PQXDH handshake (X25519 + ML-KEM-768). Every message gets its own
  key from the sending chain, and each reply starts a new X25519 DH
  step, so a compromised key heals on the next round trip. Message
  keys are erased once used; keys skipped by out-of-order delivery
  are kept for at most the 30-day delivery horizon. A long-term key
  compromise does not retrospectively decrypt prior messages.
- **Communities:** MEK rotation on every member departure. A departed
  member cannot decrypt content sent after their departure.
- **Voice channels and calls (ADR 0016, plan C7.29):** there is no voice
  MEK.
  - *A leaver cannot decrypt frames sent more than ~10 s after leaving:*
    each sender starts a new key generation when someone leaves, used
    after 5 s, with at most one rotation pending. A member who leaves
    the community (kicked, banned, departed) always triggers it, in a
    stage channel too.
  - *Late joiners cannot decrypt earlier frames:* a join ratchets the
    sender's key one step and the joiner gets only the new step.
  - *A device seized later does not open recorded calls:* media keys
    are sealed (HPKE Base) to a per-session X25519 key, erased when the
    session ends, never to the long-lived community pseudonym.

### 2.4 Reader-validates governance

The CRDT merge engine enforces permissions on the *reader* side, not
the writer side. A peer with no `MANAGE_CHANNELS` permission *can*
write a `ChannelCreated` entry; honest readers ignore it. This means:

- A misbehaving client that ignores permission rules corrupts only its
  own view.
- There is no privileged writer who can be coerced into writing forged
  governance.
- Banned peers continue to "write" garbage but have no effect on
  honest peers.

### 2.5 Notification-only gossip

For a channel message, gossip carries only that a record changed
(`WatchRelay { record_key, subkey, content_hash, observer_pseudonym }`,
or a ring watcher's `HeadAdvanced` hint), not ciphertext. The actual
MEK-encrypted message lives in its author's channel outbox in the DHT;
recipients fetch it from there (5 replicas) rather than from
the gossip mesh (50–100+ nodes). This dramatically reduces the
ciphertext-distribution surface available to harvest-now-decrypt-later
adversaries. See [`../architecture/communities.md` §2](../architecture/communities.md#2-three-path-delivery).

### 2.6 Strand Relay for unreachable peers

When direct routing fails, friends forward an opaque envelope through
a mutual friend. The relay friend cannot read content (encrypted to
the recipient's key); the sender cannot identify which friend is
relaying (opaque pool with dummy padding); the recipient cannot link
the relay-routed delivery back to the sender's failed direct attempts
(different routes, different timing). See [`../protocol/relay.md`](../protocol/relay.md).

### 2.7 Bundled, local-only game database

Game detection uses a JSON database that ships with the binary — no
remote service is queried. Output goes only to friends with explicit
presence visibility. The user's process list never leaves the device.

Friend presence itself is not public (plan E2.5): the profile's STATUS
and GAME_INFO subkeys are AES-256-GCM-sealed under a 32-byte friends key
(`rekindle_secrets::friend_presence`, AAD `rekindle-friend-presence-v1 ‖
epoch ‖ subkey ‖ owner`) that each accepted friend receives inside the
Double Ratchet as `FriendsKey` (0x0106), because the profile record is
readable by anyone who learns its key. A new epoch is minted and sent to
the remaining friends on every unfriend or block, so a removed peer reads
nothing written after; a value that does not open is dropped, never shown.

### 2.8 Opt-in, content-free push relay

Mobile push relay sends only `{ "t": "wake", "ts" }` — no content, no
record-key reference, no community ID. The platform vendor (Apple,
Google) sees only that the device might have had something happen at
time T. In today's code the relay daemon sees which DHT keys the device
cares about, which leaks community membership to its operator, and the
registration leaves through the identity-bearing DM frame path
(`src-tauri/src/services/push_relay.rs:62`), so the relay also learns the
identity. The target (plan E5.2, E5.6) closes that: the device registers
under a `device_relay_key`, a key derived for that relay alone and never its
identity key (distinct from `relay_pseudonym`, which stays the relay's own
address), and names opaque watch tokens, never
raw record keys (SimpleX NTF). A registration expires unless it is
re-signed within 14 days, and the wake carries no timestamp
(`{ "t": "wake" }`). The feature
is **opt-in** and **self-hostable** so users can decide their own
threshold.

### 2.9 No telemetry

There is no usage analytics, crash reporting, A/B testing, engagement
tracking, or "diagnostic ping" of any kind. The app does not call out
to scopecreep.zip or anywhere else for any reason during normal
operation. The only outbound traffic is Veilid network bootstrap,
peer connections, and explicit user actions. *Community insights*
(the admin view once called "analytics", gated by `VIEW_INSIGHTS`)
are aggregates computed on the device from data it already holds,
issue no network request of their own, and never leave the device.

### 2.10 Memory hygiene

Every secret type implements `Zeroize + ZeroizeOnDrop`. The vault
(`rekindle-vault`) is sealed when not in use. The CLI's `print_stdout` is denied at
the lint level — every output goes through structured renderers so
secrets cannot accidentally leak via formatted strings.

## 3. What is NOT protected

These limits are documented in [`threat-model.md`](threat-model.md);
they are restated here to be unambiguous about the privacy floor.

### 3.1 Pre-departure content cached by a member

Forward secrecy protects only future content. A member who cached a
message before being banned still has the ciphertext, and they had
the MEK at the time, so they can decrypt their cache. There is no
"erase the past" — once bytes are delivered, they exist. This is
inherent to E2E P2P.

### 3.2 Live memory of a running, unlocked app

Once the user authenticates and the vault is open, secrets
are in memory. A live memory dump (root-level malware, debugger
attach, kernel exploit) can extract them. Zeroize-on-drop limits the
exposure window for *not currently in use* secrets but cannot
eliminate live ones.

### 3.3 Social graph visible to community members

Inside a community, every member knows every other member's
pseudonym — that is what makes the gossip mesh work. The pseudonym is
unlinkable to the user's identity in other communities, but within
this community, identifiability between two pseudonyms is
non-repudiable. Voluntarily revealing "I am also pseudonym X in
community Y" creates the linkage.

### 3.4 Timing analysis on the wire

A network adversary observing many Veilid relays can do
traffic-pattern analysis: when did the user send messages, how long
were the bursts, who else's messages happened to be active at the
same time. Veilid's safety routes raise the cost; high-hop counts
raise it further. We do not pad traffic to a constant rate.

### 3.5 App-installation visibility on mobile

Push notifications go through Apple / Google. Even with content-free
wake pushes, the *fact* that this device is using Rekindle is
observable to the platform vendor. Users with this concern run
Tier 2 only or use the Tauri desktop build instead.

### 3.6 Side channels in cryptographic primitives

We use constant-time implementations from `ed25519-dalek`,
`x25519-dalek`, `aes-gcm`, etc. Hardware-level side channels (cache
timing, branch prediction, EM emanation) on shared hosts are out of
scope — this is the same caveat every cryptographic library carries.

### 3.7 Coerced unlock

Rekindle has no plausible-deniability vault, no duress passphrase, no
"second password" feature. A user coerced into unlocking their device
hands over everything the unlocked app can access. Mitigations are
device-level, not application-level.

### 3.8 Master-secret rotation (open work)

A paired device that unpairs retains the master secret. Master-secret
rotation is an open design problem because rotating it invalidates
every per-community pseudonym derived from it (cross-community
pseudonym continuity is one of our *features*, and rotation breaks
it). This is a known limitation tracked in [`../architecture/sync.md`](../architecture/sync.md).

### 3.9 Reproducible builds (open work)

Until reproducible-build CI lands, distribution binaries cannot be
audited byte-for-byte against the source tree. Source-built copies
(`cargo install --path .`) are verifiable; downloaded artifacts are
trust-the-publisher.

### 3.10 Veilid-level metadata

Veilid's safety / private routes hide identity, but the **fact** that
some node is running Veilid is visible. ISP-level observers can see
"this IP is talking to Veilid relay nodes." Bridges / pluggable
transports for Veilid are upstream work, not Rekindle's.

## 4. Threat-model boundaries at a glance

| Concern | We protect against | We do not promise against |
| --------- | ------------------- | -------------------------- |
| Reading message content | Network observers, DHT relay nodes, the Veilid network itself, push-relay vendors | Adversaries with live memory access on an unlocked device |
| Linking the user across communities | Curious peers, network observers, mass surveillance | Voluntary disclosure by the user |
| Detecting that a Rekindle community exists | Without the DHT key | Operators of relay nodes carrying a known pattern of traffic to the community's records |
| Detecting that this device runs Rekindle | Network observers (mostly — pluggable transports are upstream) | Mobile push platform vendors when Tier 3 is enabled |
| Tampering with messages | Network adversaries, malicious peers, banned members | A peer who replaces a chunk in *their own* cache and refuses to serve it (loss of availability, not integrity) |
| Mass spam | Per-sender rate limit + governance ban | A sustained botnet attack on the gossip mesh |
| Identity theft | Out-of-band verification + TOFU | Initial impersonation before key exchange happens (the user must verify out-of-band for the strongest guarantee) |
| Coerced unlock | None | Coerced unlock |
| Side channels | Constant-time crypto implementations | Hardware-level side channels |
| Long-term key compromise | Forward secrecy via Signal Double Ratchet + MEK rotation | Past sessions where the key was active |

## 5. References

- [`overview.md`](overview.md) — encryption-layer stack
- [`threat-model.md`](threat-model.md) — adversary model and STRIDE/LINDDUN
- [`crypto-primitives.md`](crypto-primitives.md) — primitive selection
- [`../architecture/communities.md`](../architecture/communities.md) — chiral-network properties
- [`../protocol/relay.md`](../protocol/relay.md) — strand and push relay properties
- [Veilid developer book](https://veilid.gitlab.io/developer-book/)
- [Signal Protocol specifications](https://signal.org/docs/)

## Read receipts

Read receipts are reciprocal and off by default: a `ReadUpTo` marker goes only to an accepted friend while our own setting is on, after a uniform 2–10 s delay, never while we are Invisible, and a received one is ignored while our setting is off (plan E2.5).
