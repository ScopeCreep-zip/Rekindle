//! Skins (plan E7.7.2), carried as `IpcRequest::Skin`: the library, the
//! identity's and the device's choice, what a window applies, the editor's
//! drafts, and the actions a skin's nodes run.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)). What
//! the app looks like, and what shows before unlock, is the user's own: no
//! agent sends any of these.

use rekindle_types::dto::skin_action::SkinAction;
use rekindle_types::dto::skin_draft::{SkinDraft, SkinDraftReport};
use rekindle_types::dto::skin_library::{
    SkinApplied, SkinApplyFailure, SkinEntry, SkinFrames, SkinLibrary, SkinServed,
};
use rekindle_types::dto::skin_run::{SkinPressed, SkinRun, SkinSelection};

use super::request::{domain, request};

request! {
    /// The skins: the built-ins and the identity's library, with the
    /// identity's choice and the device login skin.
    #[derive(Debug)]
    List,
    "SkinList", Query, Authenticated, None => SkinLibrary
}

request! {
    /// Import a `rekindle-skin/1` package: validated in
    /// `rekindle-skin-helper`, stored as its canonical package `pkg:<hash>`.
    Import { bytes: Vec<u8> },
    "SkinImport", Write, Authenticated, None => SkinEntry
}

/// A package's bytes by their length only.
impl std::fmt::Debug for Import {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkinImport")
            .field("bytes_len", &self.bytes.len())
            .finish()
    }
}

request! {
    /// Remove `pkg:<hash>` from the library; the identity's skin in use is
    /// refused.
    #[derive(Debug)]
    Remove { id: String },
    "SkinRemove", Write, Authenticated, None => SkinLibrary
}

request! {
    /// The identity's skin: a built-in or a library package (a dedicated
    /// preference setter until E6.8's `PatchPreferences` absorbs it).
    #[derive(Debug)]
    Select { id: String },
    "SkinSelect", Write, Authenticated, None => SkinLibrary
}

request! {
    /// The device login skin, visible before unlock: a built-in, or a
    /// stripped render-only copy of a library package.
    #[derive(Debug)]
    SetLogin { id: String },
    "SkinSetLogin", Write, Authenticated, None => SkinLibrary
}

request! {
    /// Settle the "Keep this skin?" trial of `pkg:<hash>` (plan E7.7.2
    /// "Apply"): `keep` makes it the identity's skin, otherwise the skin
    /// chosen before it comes back now. Without one the Host reverts it
    /// `rekindle_types::dto::skin_library::SKIN_TRIAL_MS` after the select.
    #[derive(Debug)]
    Keep { id: String, keep: bool },
    "SkinKeep", Write, Authenticated, None => SkinLibrary
}

request! {
    /// What a window applies: `id`, or with `None` the resolution (the
    /// identity's choice while unlocked, else the device login skin). The
    /// login window applies the device login skin before unlock (plaintext
    /// by design, threat model Z16).
    #[derive(Debug)]
    Get { id: Option<String> },
    "SkinGet", Query, Open, None => SkinApplied
}

request! {
    /// One file of the `skin://` scheme by its URL path
    /// (`/{package}/{file}`, `rekindle_skin::serve`): a built-in, the
    /// device login copy, or (unlocked) a library package.
    #[derive(Debug)]
    File { path: String },
    "SkinFile", Query, Open, None => SkinServed
}

request! {
    /// The shown skin's window frame layouts with each tile's 1-bit mask
    /// (plan SK0 S3): the shell cuts its windows to their silhouettes
    /// from these, computed in Rust, never from the webview.
    #[derive(Debug)]
    Frames,
    "SkinFrames", Query, Open, None => SkinFrames
}

request! {
    /// The skin editor (plan E7.7.5): the Host's report on a draft, every
    /// declared pair's ratio and pass/fail, the suggested passing colours
    /// and the draft's token stylesheet (a read; nothing is stored).
    ValidateDraft {
        #[serde(with = "rekindle_types::wire_json")]
        draft: SkinDraft,
    },
    "SkinValidateDraft", Query, Authenticated, None => SkinDraftReport
}

impl std::fmt::Debug for ValidateDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkinValidateDraft")
            .field("tokens", &self.draft.tokens.len())
            .finish()
    }
}

request! {
    /// "Start from the current skin": `id`'s active variant as a draft, or
    /// with `None` the skin this device shows now.
    #[derive(Debug)]
    DraftStart { id: Option<String> },
    "SkinDraftStart", Query, Authenticated, None => SkinDraft
}

request! {
    /// Export a draft: built, validated in `rekindle-skin-helper` (refused
    /// while any check fails, naming it) and written to `path`, a file the
    /// user chose; answers the package's address.
    ExportDraft {
        #[serde(with = "rekindle_types::wire_json")]
        draft: SkinDraft,
        path: String,
    },
    "SkinExportDraft", Write, Authenticated, None => String
}

/// A path the user chose by its length only.
impl std::fmt::Debug for ExportDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkinExportDraft")
            .field("tokens", &self.draft.tokens.len())
            .field("path_len", &self.path.len())
            .finish()
    }
}

request! {
    /// Region import: the draft's whole package (its source's assets and
    /// imported regions) through `rekindle-skin-helper`, refused with the
    /// rule it breaks; answers the package's address (nothing is stored).
    DraftCheck {
        #[serde(with = "rekindle_types::wire_json")]
        draft: SkinDraft,
    },
    "SkinDraftCheck", Query, Authenticated, None => String
}

impl std::fmt::Debug for DraftCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkinDraftCheck")
            .field("tokens", &self.draft.tokens.len())
            .field("regions", &self.draft.regions.len())
            .finish()
    }
}

request! {
    /// The JSON Schema of a skin token file for DTCG tools (Figma plugins,
    /// Style Dictionary), written to `path`, a file the user chose.
    ExportSchema { path: String },
    "SkinExportSchema", Write, Authenticated, None => ()
}

impl std::fmt::Debug for ExportSchema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkinExportSchema")
            .field("path_len", &self.path.len())
            .finish()
    }
}

/// Run the action a skin node's trigger names (plan SK2-A4, design §2.2).
/// A feature action runs as its own request through the intent gate, and
/// any other is the window's shell's to run: both answer a
/// [`SkinPressed`]. `window` is the calling window's label (lead decision
/// 48: each window has its own selection, a chat window its own peer).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct RunAction {
    pub window: String,
    pub node: String,
    #[serde(with = "rekindle_types::wire_json")]
    pub action: SkinAction,
    /// What the Host resolved the action to, when that is not a feature.
    /// Never on the wire: only the Host's own resolution sets it, over
    /// whatever was there.
    #[serde(skip)]
    resolved: Option<SkinRun>,
}

impl RunAction {
    /// The press of `node` in `window`, as a client sends it.
    #[must_use]
    pub fn press(window: String, node: String, action: SkinAction) -> Self {
        Self {
            window,
            node,
            action,
            resolved: None,
        }
    }

    /// This press, resolved to `run`.
    #[must_use]
    pub fn resolved_to(mut self, run: SkinRun) -> Self {
        self.resolved = Some(run);
        self
    }

    /// What the Host resolved it to; `None` for a press that reached its
    /// handler without passing the Host's resolution.
    #[must_use]
    pub fn resolved(&self) -> Option<&SkinRun> {
        self.resolved.as_ref()
    }
}

request!(@facts RunAction, "RunSkinAction", Write, Authenticated, None => SkinPressed);

/// A node's name by its length only.
impl std::fmt::Debug for RunAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunSkinAction")
            .field("window", &self.window)
            .field("node_len", &self.node.len())
            .field("action", &self.action)
            .field("resolved", &self.resolved.is_some())
            .finish()
    }
}

request! {
    /// Set or clear what the window labelled `window` has selected, the
    /// selection a selection-dependent skin action acts on.
    SelectionSet {
        window: String,
        #[serde(with = "rekindle_types::wire_json")]
        selection: Option<SkinSelection>,
    },
    "SkinSelectionSet", Write, Authenticated, None => ()
}

/// Whether something is selected, never what.
impl std::fmt::Debug for SelectionSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkinSelectionSet")
            .field("window", &self.window)
            .field("selected", &self.selection.is_some())
            .finish()
    }
}

request! {
    /// The window labelled `window` could not apply `skin` and kept the
    /// one it shows; the Host logs it, tells the window and Settings, and
    /// reverts `skin` if it is on trial. Sent before unlock too: the login
    /// window reports its device skin. `skin` is absent if the desktop
    /// timed out before receiving the selected skin. Answers the Host's
    /// words for the failure, which the window shows.
    #[derive(Debug)]
    ApplyFailed {
        window: String,
        skin: Option<String>,
        #[serde(with = "rekindle_types::wire_json")]
        cause: SkinApplyFailure,
    },
    "SkinApplyFailed", Write, Open, None => String
}

domain! {
    /// A skin request. The order is the wire: a request is added at the
    /// end.
    SkinRequest in Skin {
        List,
        Import,
        Remove,
        Select,
        SetLogin,
        Keep,
        Get,
        File,
        Frames,
        ValidateDraft,
        DraftStart,
        ExportDraft,
        DraftCheck,
        ExportSchema,
        RunAction,
        SelectionSet,
        ApplyFailed,
    }
}
