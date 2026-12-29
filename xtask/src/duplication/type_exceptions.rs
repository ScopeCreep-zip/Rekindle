//! The type names two crates may both declare, each with the reason.

/// Type names that may legitimately exist in more than one crate.
///
/// Keyed on the exact `crate::Type` site list, like the body gate: a
/// bare name would exempt every future collision under that name too.
pub(super) const DUPLICATE_TYPE_EXCEPTIONS: &[(&[&str], &str)] = &[
    // ── Per-crate error types ────────────────────────────────────
    // Rust API Guidelines, "Error types are meaningful and
    // well-behaved": *"Define a meaningful error type specific to your
    // crate or to the individual function."* Same-name error enums in
    // different crates are the prescribed practice, not a collision —
    // each crate owns its namespace.
    (
        &[
            "rekindle-crypto::CryptoError",
            "rekindle-types::CryptoError",
        ],
        "Tier 1 owns the seven shared conditions; rekindle-crypto WRAPS \
         them as `Core(#[from] CoreCryptoError)` and adds four \
         Signal-specific ones. The wrap is the point — a caller can \
         handle either level.",
    ),
    (
        &[
            "rekindle-gossip::GossipError",
            "rekindle-types::GossipError",
        ],
        "Same shape as CryptoError: Tier 1 names the shared conditions \
         (broadcast failure, rate limiting, envelope validity) and \
         rekindle-gossip wraps them as `Core(#[from] …)` alongside its \
         own three. Before this branch both were in scope in that crate \
         at once, returned by different modules, with only one exported.",
    ),
    // ── Same name, genuinely different concepts ──────────────────
    (
        &["rekindle-audit::AuditEntry", "rekindle-node::AuditEntry"],
        "rekindle-audit's is a hash-chain link — `cursor`, `prev_mac`, \
         `mac`, `record`. rekindle-node's is the IPC audit record the \
         chain carries — sequence, timestamps, sender name, security \
         level, event type. One is the envelope, one is the contents.",
    ),
    (
        &[
            "rekindle-channel::AutoModAction",
            "rekindle-codec::AutoModAction",
        ],
        "protocol's is the configured *action* a rule takes \
         (BlockMessage, AlertModerators{channel_id}, \
         TimeoutMember{duration}, LogOnly). channel's is the local \
         *outcome* of evaluating a message (Allow, BlockLocally, \
         BlurContent, AlertModerators). Rule config versus evaluation \
         result — merging them would make an unrepresentable state \
         representable.",
    ),
    (
        &["rekindle-tui::ChannelEntry", "rekindle-types::ChannelEntry"],
        "Tier 1's is the channel *log* entry — the enum of things \
         written to a channel record (Message with MEK ciphertext, \
         reactions, edits). The CLI's is a TUI row: id, name, kind, \
         category, unread count, sort order. Unrelated beyond the word \
         'channel'; the CLI's should probably be `ChannelTreeRow`.",
    ),
    (
        &["rekindle (src-tauri)::Message", "rekindle-ipc::Message"],
        "rekindle-ipc's is the generic IPC envelope `Message<T>` — \
         wire version, UUIDv7 id, correlation id, dual clock, \
         classification. src-tauri's is a chat message DTO for the \
         frontend. Same word, different layers of the stack.",
    ),
    (
        &[
            "rekindle (src-tauri)::SharedState",
            "rekindle-transport::SharedState",
        ],
        "transport's is a struct of atomics tracking Veilid attachment, \
         peer counts and latency. src-tauri's is \
         `type SharedState = Arc<AppState>`. Not comparable.",
    ),
    // ── Codec boundaries: domain type vs its wire DTO ─────────────
    (
        &[
            "rekindle-codec::MekTransferPayload",
            "rekindle-transport::MekTransferPayload",
        ],
        "Two wire forms. protocol's is the Cap'n Proto envelope payload \
         (`community_id`, `channel_id: Option`, `sender_pseudonym`); \
         transport's is the local RPC form (`channel_id: String`, \
         `rotator_pseudonym_hex`). `payload/rpc.rs` already documents \
         which is on which wire, and the bare-envelope path deliberately \
         carries protocol's.",
    ),
    (
        &["rekindle (src-tauri)::RoleDto", "rekindle-codec::RoleDto"],
        "src-tauri's serialises `permissions` as a string \
         (`serialize_u64_as_string`): a u64 above 2^53-1 loses low bits \
         through JavaScript's Number, which silently strips \
         ADMINISTRATOR (bit 3) from the Owner role. protocol's is the \
         Rust-to-Rust form with no such constraint.",
    ),
    // ── One finding, three names: the two frontends have parallel
    //    view and event vocabularies. Recorded as exceptions because
    //    converging them is an architecture change, not a rename.
    (
        &[
            "rekindle (src-tauri)::CommunityDetail",
            "rekindle-types::CommunityDetail",
        ],
        "Tier 1's is what the CLI renders; src-tauri's is what the Tauri \
         frontend renders, and carries icon/banner hashes the CLI has no \
         use for. The presence and voice splits of the same shape \
         have since been converged onto Tier 1; this one is a real \
         difference in what each frontend renders, not drift.",
    ),
    (
        &["rekindle-codec::GameInfo", "rekindle-types::GameInfo"],
        "Two different wire forms, not one type in two places. \
         protocol's is the 1:1 rich-presence payload the Cap'n Proto \
         codec encodes — `game_id: u32`, `elapsed_seconds: u32`, a \
         `server_info` field, snake_case on the wire. Tier 1's is the \
         community presence form — `game_id: Option<String>`, \
         `elapsed_seconds: Option<u64>`, no `server_info`, camelCase. \
         Converging them is a Cap'n Proto presence schema change, not a \
         rename; recorded here so the next reader sees the difference \
         is deliberate rather than assuming they are interchangeable.",
    ),
    (
        &["rekindle-files::MockCalls", "rekindle-video::MockCalls"],
        "Per-crate test doubles: same idiom, different domain fields. \
         The migration plan examined these and declined them by name.",
    ),
    (
        &["rekindle-files::MockDeps", "rekindle-video::MockDeps"],
        "Same as MockCalls — a shared mock would couple two unrelated \
         Deps traits so one crate's test could not move without the \
         other's.",
    ),
    (
        &[
            "rekindle-governance-runtime::CommunityMembership",
            "rekindle-transport::CommunityMembership",
        ],
        "Deliberate, and documented in the migration plan (2.3): \
         transport's is the daemon's persisted session record; the \
         runtime crate's is the all-Option snapshot that crosses the \
         Deps boundary. Converging them would drag host-shaped state \
         across the adapter horizon, which is the opposite of the \
         services-pattern design.",
    ),
    (
        &[
            "rekindle-video-capture::EncodedFrame",
            "rekindle-voice::EncodedFrame",
        ],
        "Two unrelated media chunks, one per media crate. \
         rekindle-video-capture's is a single compressed VP9 video frame \
         (`payload`, `keyframe`) for the peer egress branch; \
         rekindle-voice's is a single Opus-encoded audio packet. Same \
         word, different media, different crates — each owns its \
         namespace (the GStreamer path's copy escapes this gate only by \
         file ordering; making the collision explicit here is the fix).",
    ),
    // ── The session model's vocabulary (rekindle-workspace) ───────
    // A pure crate of sessions, tabs, panes and their layout. Its nouns
    // are the field's own (a layout, a split, a session, a target), and
    // each meets an unrelated type that another crate keeps to itself.
    (
        &["rekindle-skin::Layout", "rekindle-workspace::Layout"],
        "workspace's is a tab's split tree of panes. skin's are two \
         crate-internal enums: which of the two XML-era window layouts \
         an imported skin has, and how a chat's action strip is laid.",
    ),
    (
        &["rekindle-skin::Axis", "rekindle-workspace::Axis"],
        "workspace's is how a split places its children, row or column. \
         skin's is private to the anchor pass: one axis's attribute \
         names in a skin tree.",
    ),
    (
        &["rekindle-skin::Area", "rekindle-workspace::Area"],
        "workspace's is a rectangle of terminal cells. skin's is a box \
         on a window in logical pixels, an alias for a tuple of four \
         `i64`.",
    ),
    (
        &["rekindle-skin::Cell", "rekindle-workspace::Cell"],
        "workspace's is one cell of the terminal, `(x, y)`. skin's is \
         how one slot of a nine-piece frame draws.",
    ),
    (
        &["rekindle-skin::Node", "rekindle-workspace::Node"],
        "workspace's is a node of the split tree, visible only inside \
         `layout`. skin's is one element of an imported skin's XML.",
    ),
    (
        &["rekindle-media-bwe::Split", "rekindle-workspace::Split"],
        "workspace's is two or more panes along one axis, visible only \
         inside `layout`. media-bwe's is one route's bitrate divided \
         between the encoders.",
    ),
    (
        &["rekindle-node::Side", "rekindle-workspace::Side"],
        "workspace's is a direction on the screen. node's is private to \
         the call adapter: which end of a call a row is.",
    ),
    (
        &["rekindle-skin::Target", "rekindle-workspace::Target"],
        "workspace's is what a pane shows. skin's are three importers' \
         own answers to what one colour or item of a foreign skin \
         became.",
    ),
    (
        &["rekindle-skin::Change", "rekindle-workspace::Change"],
        "workspace's is a change a terminal asks of a session. skin's \
         is one change a walk over a dialog's tree made.",
    ),
    (
        &["rekindle-outbox::Step", "rekindle-workspace::Step"],
        "workspace's is what a pure state machine returns: the next \
         state and its effects, generic over both. outbox's names which \
         write a host applies to a stored row.",
    ),
    (
        &[
            "rekindle-transport::Session",
            "rekindle-workspace::Session",
            "vendor::Session",
        ],
        "Three unrelated sessions. workspace's is a named set of tabs \
         and panes. transport's is the local user's signed-in state. \
         The vendored WebDriver plugin's is a WebDriver session.",
    ),
    (
        &["rekindle-transport::Applied", "rekindle-workspace::Applied"],
        "workspace's is an accepted change to a session, with the \
         session it made. transport's is private to the direct-message \
         handlers: what applying one frame came to.",
    ),
    (
        &["rekindle-ipc::Refusal", "rekindle-workspace::Refusal"],
        "ipc's is a refused request as the bus carries it: code, words \
         and remediation. workspace's is the closed set of reasons a \
         session operation is refused, which the Host turns into the \
         former.",
    ),
    (
        &[
            "rekindle-client::Refused",
            "rekindle-crypto::Refused",
            "rekindle-workspace::Refused",
        ],
        "Each names why its own crate's act was refused, and the sets \
         share no member: a change to a workspace, opening a session on \
         the Host, a sealed pre-session frame.",
    ),
    // ── The connection machine (rekindle-client `attach`) ─────────
    (
        &["rekindle-calls::Effect", "rekindle-client::Effect"],
        "Each is what its own state machine asks its runtime to do: \
         the call machine of transport, media and timers; the \
         connection machine of subscribing, reading a session and \
         waiting.",
    ),
    (
        &["rekindle (src-tauri)::State", "rekindle-client::State"],
        "client's is the connection machine's state. src-tauri's is \
         private to one module: what a window's skin load holds.",
    ),
    (
        &["rekindle-client::Attempt", "rekindle-transport::Attempt"],
        "client's numbers one opening of a session, so an answer to an \
         earlier one is told apart. transport's is how one send of an \
         outbox row went.",
    ),
    (
        &["rekindle-client::Ended", "rekindle-db::Ended"],
        "client's is why an attachment is over. db's is which of a \
         peer's outbox streams a change ends.",
    ),
    (
        &["rekindle-client::Update", "rekindle-db::Update"],
        "client's is what a frontend acts on from the connection \
         driver. db's is an outbox row's new scheduling and state.",
    ),
    // ── The terminal client (rekindle-tui, a program) ─────────────
    // None of its types leaves the crate; each is named for what it is
    // in the module that owns it (`key::Key`, `list::Row`).
    (
        &[
            "rekindle-crypto::Key",
            "rekindle-db::Key",
            "rekindle-tui::Key",
        ],
        "tui's is one key press. crypto's is a private alias for 32 \
         bytes wiped on drop. db's is private to the repositories: a \
         conversation as a row names it.",
    ),
    (
        &["rekindle-events::Input", "rekindle-tui::Input"],
        "tui's is what came in from the terminal, a key or a pasted \
         text. events' is what a typing sender does with one report.",
    ),
    (
        &["rekindle-db::Start", "rekindle-tui::Start"],
        "tui's is the mode a keymap starts in. db's is a group ring's \
         start and its invitee legs.",
    ),
    (
        &["rekindle-node::Resolved", "rekindle-tui::Resolved"],
        "tui's is what the keys typed so far mean. node's is what a \
         pressed skin action was resolved to.",
    ),
    (
        &["rekindle-node::Group", "rekindle-tui::Group"],
        "tui's is where an action is listed in help. node's is a group \
         DM as a skin's capabilities see it.",
    ),
    (
        &["rekindle-node::Selected", "rekindle-tui::Selected"],
        "tui's is the message the cursor is on. node's are what a \
         window has selected, for a skin's actions and capabilities.",
    ),
    (
        &["rekindle-skin::Body", "rekindle-tui::Body"],
        "tui's is what a message row says. skin's is a served file's \
         bytes and media type.",
    ),
    (
        &["rekindle-db::Loaded", "rekindle-tui::Loaded"],
        "tui's is how far a conversation's history is loaded. db's is \
         a session as it was read back, with which copy was used.",
    ),
    (
        &[
            "rekindle-node::MessageChange",
            "rekindle-tui::MessageChange",
        ],
        "tui's is what an event does to a row the store holds: an \
         edit, a delete, a reaction, a delivery state. node's is what \
         our own edit or delete does to our message as it is queued.",
    ),
    (
        &["rekindle-node::Room", "rekindle-tui::Room"],
        "tui's is a voice room or call as its events tell it. node's \
         is the selected group's state for a skin.",
    ),
    (
        &["rekindle-db::Row", "rekindle-tui::Row"],
        "tui's is one drawn line of a list. db's is one stored outbox \
         row.",
    ),
    (
        &["rekindle-node::Shown", "rekindle-tui::Shown"],
        "tui's is what a pane is drawn from. node's is whether an \
         Infoview is shown in the conversation it would open.",
    ),
    (
        &["rekindle-node::Standing", "rekindle-tui::Standing"],
        "tui's is whether a pane's target can be shown. node's is an \
         outbox author's standing in the merged governance state.",
    ),
    (
        &["rekindle-channel::Verdict", "rekindle-tui::Verdict"],
        "tui's is how a review overlay ended. channel's is the ingest \
         gate's answer for one post.",
    ),
    (
        &["rekindle-tui::Done", "rekindle-types::Done"],
        "types' is a Host call that ran, with its undo offer, as the \
         desktop's commands answer it. tui's is a finished background \
         job and what its answer is for.",
    ),
    (
        &["rekindle-image::Frames", "rekindle-tui::Frames"],
        "tui's joins many requests to draw into one frame. image's is \
         how many frames of a GIF to read.",
    ),
    (
        &["rekindle (src-tauri)::Asked", "rekindle-tui::Asked"],
        "Each records what its own frontend asked, so an answer is \
         read as that: the desktop a held link or skin press, the \
         terminal client a composer's request.",
    ),
    // ── The rest ──────────────────────────────────────────────────
    (
        &["rekindle-db::Answer", "rekindle-node::Answer"],
        "db's is the answer to a friend request as it is stored. \
         node's is a private alias for what a handler of a request \
         returns.",
    ),
    (
        &["rekindle-db::Floor", "rekindle-skin::Floor"],
        "db's is where the time authority goes on from in one scope. \
         skin's is which accessibility floor a colour pair is held to.",
    ),
    (
        &["rekindle-db::Stored", "rekindle-node::Stored"],
        "db's is a stored session with its revision. node's is private \
         to the own-records module: the record keys as the identity \
         row and the vault hold them.",
    ),
    (
        &[
            "rekindle-codec::IdentityRotated",
            "rekindle-types::IdentityRotated",
        ],
        "codec's is the signed notice a friend is sent over the old \
         session (0x0108). types' is the answer to the rotate request: \
         the new key and how many friends were told.",
    ),
];
