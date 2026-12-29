//! The skin requests (plan E7.7.2 "Host"): the identity's library, its
//! skin choice and the device login skin, one implementation on both
//! hosts. A package enters the library only as the canonical package
//! `rekindle-skin-helper` returns; an id that names no built-in and no
//! library row is refused.
//!
//! `SkinGet`, `SkinFile` (the `skin://` scheme's bytes) and
//! `SystemEvent::SkinChanged` are the serving-and-apply half ([`serve`]).

pub(crate) mod actions;
#[cfg(test)]
mod actions_routes_tests;
#[cfg(test)]
mod actions_test_support;
#[cfg(test)]
mod actions_tests;
#[cfg(test)]
mod call_fixtures;
pub(crate) mod capability;
#[cfg(test)]
mod capability_tests;
pub(crate) mod community;
#[cfg(test)]
mod community_row_tests;
#[cfg(test)]
mod community_tests;
mod draft;
pub(crate) mod failure;
mod gaps;
pub(crate) mod held_press;
pub(crate) mod ids;
mod launchers;
#[cfg(test)]
mod leave_tests;
pub(crate) mod login;
#[cfg(test)]
mod popup_selection_tests;
pub(crate) mod press_trace;
pub(crate) mod reads;
pub(crate) mod rooms;
pub(crate) mod serve;
mod shown;
pub(crate) mod signals;
#[cfg(test)]
mod signals_tests;
mod trial;
mod world;

use rekindle_db::repo::{preferences, skins};
use rekindle_ipc::protocol::{skin, Handle, IpcResponse, Refusal, Request, SkinRequest};
use rekindle_skin::helper::{self, HelperError, HelperOpts};
use rekindle_skin::{builtin, conform, manifest, package};
use rekindle_types::dto::skin::SkinManifest;
use rekindle_types::dto::skin_library::{SkinEntry, SkinLibrary};
use rekindle_types::dto::skin_run::{ShellOp, ShellPanel, SkinPressed, SkinRun};
use rekindle_types::subscription_events::{SubscriptionEvent, SystemEvent};

use crate::daemon::dispatch::{state_error, DaemonContext};
use crate::daemon::DaemonState;
use ids::{SkinId, PKG};

pub(crate) use ids::check;
pub(crate) use shown::ShownGrounds;
pub(crate) use trial::TrialSlot;

/// The Host's skin state, one field of the context.
#[derive(Default)]
pub(crate) struct SkinState {
    /// Where `rekindle-skin-helper` is (plan E7.7.2): beside this
    /// executable, found on the first skin import.
    pub(crate) helper: std::sync::OnceLock<HelperOpts>,
    /// The library skin on trial ("Keep this skin?", plan E7.7.2), which
    /// the Host reverts unless it is kept.
    pub(crate) trial: TrialSlot,
    /// The role-tag grounds of the skin this device shows, so role colours
    /// read on an imported skin too (`shown`).
    pub(crate) grounds: ShownGrounds,
    /// Each skin window's selection (plan SK2-A4).
    pub(crate) selection: actions::Selections,
    /// Each open popup's launcher (plan SK2-N4).
    pub(crate) launchers: actions::Launchers,
    /// Each skin window's current view (SK2-G §8, `SearchFor`).
    pub(crate) views: actions::Views,
    /// Each skin window's state signals (plan SK2-A4 step 3).
    pub(crate) signals: signals::SignalState,
    /// The apply failures already told, so N windows failing one skin the
    /// same way publish one `SkinApplyFailed` (`failure`).
    pub(crate) failures: failure::ToldFailures,
    /// The reviews held for a feature a press asked for, so that their
    /// commit answers as the press does (`held_press`).
    pub(crate) held_presses: held_press::HeldPresses,
}

/// Route one skin request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: SkinRequest,
) -> IpcResponse {
    // The library and the editor work on the identity's database and this
    // device's data root, with no record written to the network. So they
    // need only an unlocked identity, and a detached network refuses none
    // (walk 24: ST9 and ST10, sent while the node was still attaching,
    // were refused "cannot perform write operation in state 'detached'").
    // What a window applies, presses, selects or reports is answered in
    // any state: the login window does all four before unlock.
    let needs_identity = match &request {
        SkinRequest::List(_)
        | SkinRequest::Get(_)
        | SkinRequest::File(_)
        | SkinRequest::Frames(_)
        | SkinRequest::RunAction(_)
        | SkinRequest::SelectionSet(_)
        | SkinRequest::ApplyFailed(_) => false,
        SkinRequest::Import(_)
        | SkinRequest::Remove(_)
        | SkinRequest::Select(_)
        | SkinRequest::SetLogin(_)
        | SkinRequest::Keep(_)
        | SkinRequest::ValidateDraft(_)
        | SkinRequest::DraftStart(_)
        | SkinRequest::ExportDraft(_)
        | SkinRequest::DraftCheck(_)
        | SkinRequest::ExportSchema(_) => true,
    };
    if needs_identity && !state.can_query() {
        return state_error(state, "write");
    }
    request.route(&Skins { ctx }).await
}

/// What answers every skin request.
struct Skins<'a> {
    ctx: &'a DaemonContext,
}

/// What a handler answers: its request's own type.
type Told<R> = Result<<R as Request>::Answer, Refusal>;

/// What this module's functions answer. Its refusals are the Host's shared
/// ones (no identity, no database), which are whole responses.
type Answer<T> = Result<T, IpcResponse>;

fn told<T>(answer: Answer<T>) -> Result<T, Refusal> {
    answer.map_err(Refusal::of)
}

impl Handle<skin::List> for Skins<'_> {
    async fn handle(&self, _: skin::List) -> Told<skin::List> {
        told(list(self.ctx).await)
    }
}

impl Handle<skin::Get> for Skins<'_> {
    async fn handle(&self, r: skin::Get) -> Told<skin::Get> {
        told(serve::get(self.ctx, r.id).await)
    }
}

impl Handle<skin::File> for Skins<'_> {
    async fn handle(&self, r: skin::File) -> Told<skin::File> {
        told(serve::file(self.ctx, &r.path).await)
    }
}

impl Handle<skin::Frames> for Skins<'_> {
    async fn handle(&self, _: skin::Frames) -> Told<skin::Frames> {
        told(serve::frames(self.ctx).await)
    }
}

impl Handle<skin::Import> for Skins<'_> {
    async fn handle(&self, r: skin::Import) -> Told<skin::Import> {
        told(import(self.ctx, r.bytes).await)
    }
}

impl Handle<skin::Remove> for Skins<'_> {
    async fn handle(&self, r: skin::Remove) -> Told<skin::Remove> {
        told(remove(self.ctx, r.id).await)
    }
}

impl Handle<skin::Select> for Skins<'_> {
    async fn handle(&self, r: skin::Select) -> Told<skin::Select> {
        told(select(self.ctx, r.id).await)
    }
}

impl Handle<skin::SetLogin> for Skins<'_> {
    async fn handle(&self, r: skin::SetLogin) -> Told<skin::SetLogin> {
        told(set_login(self.ctx, r.id).await)
    }
}

impl Handle<skin::Keep> for Skins<'_> {
    async fn handle(&self, r: skin::Keep) -> Told<skin::Keep> {
        told(trial::keep(self.ctx, &r.id, r.keep).await)?;
        told(list(self.ctx).await)
    }
}

impl Handle<skin::ValidateDraft> for Skins<'_> {
    async fn handle(&self, r: skin::ValidateDraft) -> Told<skin::ValidateDraft> {
        told(draft::validate(r.draft).await)
    }
}

impl Handle<skin::DraftStart> for Skins<'_> {
    async fn handle(&self, r: skin::DraftStart) -> Told<skin::DraftStart> {
        told(draft::start(self.ctx, r.id).await)
    }
}

impl Handle<skin::ExportDraft> for Skins<'_> {
    async fn handle(&self, r: skin::ExportDraft) -> Told<skin::ExportDraft> {
        told(draft::export(self.ctx, r.draft, r.path).await)
    }
}

impl Handle<skin::DraftCheck> for Skins<'_> {
    async fn handle(&self, r: skin::DraftCheck) -> Told<skin::DraftCheck> {
        told(draft::check(self.ctx, r.draft).await).map(|checked| checked.address())
    }
}

impl Handle<skin::ExportSchema> for Skins<'_> {
    async fn handle(&self, r: skin::ExportSchema) -> Told<skin::ExportSchema> {
        told(draft::export_schema(r.path).await)
    }
}

/// A press the window's shell runs. `HostApi::call` resolved it before
/// clearance (`actions::resolve`); a feature press never comes here, since
/// it was replaced by its feature's request. A view switch pressed in a
/// popup is handed to its launcher, and the window pressed is told so.
impl Handle<skin::RunAction> for Skins<'_> {
    fn handle(
        &self,
        r: skin::RunAction,
    ) -> impl std::future::Future<Output = Told<skin::RunAction>> + Send {
        std::future::ready(self.pressed(&r))
    }
}

impl Skins<'_> {
    /// What follows an admitted press.
    fn pressed(&self, r: &skin::RunAction) -> Told<skin::RunAction> {
        let ctx = self.ctx;
        let run = r.resolved().cloned().ok_or_else(|| {
            Refusal::new(
                500,
                "a skin press reached its handler without being resolved",
            )
        })?;
        if matches!(
            run,
            SkinRun::Shell(ShellOp::OpenPanel(ShellPanel::Notifications))
        ) {
            ctx.journal.acknowledge_alerts();
        }
        ctx.skin.signals.poke();
        let (run, elsewhere) = actions::addressed(&ctx.skin.launchers, &r.window, run);
        ctx.skin.views.record(&r.window, &run, elsewhere.as_ref());
        if let Some((window, op)) = elsewhere {
            ctx.publish_event(SubscriptionEvent::System(SystemEvent::SkinShell {
                window,
                op,
            }));
        }
        Ok(SkinPressed::Run(run))
    }
}

/// A changed selection recomposes the Infoviews that follow it (plan
/// E7.15, IV5).
impl Handle<skin::SelectionSet> for Skins<'_> {
    fn handle(
        &self,
        r: skin::SelectionSet,
    ) -> impl std::future::Future<Output = Told<skin::SelectionSet>> + Send {
        let ctx = self.ctx;
        let changed = ctx.skin.selection.get(&r.window) != r.selection;
        ctx.skin.selection.set(&r.window, r.selection);
        ctx.skin.signals.poke();
        if changed {
            ctx.infoview.selection_changed(&r.window);
        }
        std::future::ready(Ok(()))
    }
}

impl Handle<skin::ApplyFailed> for Skins<'_> {
    async fn handle(&self, r: skin::ApplyFailed) -> Told<skin::ApplyFailed> {
        told(failure::report(self.ctx, r.window, r.skin, r.cause).await)
    }
}

fn not_found(id: &str) -> IpcResponse {
    IpcResponse::error(
        404,
        format!("no skin {id}: no built-in and no library package"),
    )
}

fn failed(what: &str, e: impl std::fmt::Display) -> IpcResponse {
    IpcResponse::error(500, format!("{what}: {e}"))
}

/// The helper's location: beside this executable, found on first use.
fn helper_opts(ctx: &DaemonContext) -> Answer<HelperOpts> {
    if let Some(opts) = ctx.skin.helper.get() {
        return Ok(opts.clone());
    }
    let opts = HelperOpts::beside_current_exe().map_err(|e| failed("skin helper", e))?;
    Ok(ctx.skin.helper.get_or_init(|| opts).clone())
}

/// A package's manifest; every package here passed the pipeline.
fn manifest_of(bytes: &[u8]) -> Answer<SkinManifest> {
    package::read(bytes)
        .and_then(|p| manifest::parse(&p))
        .map_err(|e| failed("skin manifest unreadable", e))
}

/// `SkinImport`: the helper validates, the canonical package is stored.
async fn import(ctx: &DaemonContext, bytes: Vec<u8>) -> Answer<SkinEntry> {
    let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
    let opts = helper_opts(ctx)?;
    let (canonical, shorts) = rekindle_lifecycle::run_blocking(move || {
        helper::validate(&bytes, &opts).map(|c| {
            let shorts = conform::short_targets_of(&c.bytes);
            (c, shorts)
        })
    })
    .await
    .map_err(|e| failed("skin helper task", e))?
    .map_err(|e| match e {
        HelperError::Refused(rule) => IpcResponse::error(400, format!("skin refused: {rule}")),
        other => failed("skin not validated", other),
    })?;
    let short_targets = shorts.map_err(|e| failed("skin targets unreadable", e))?;
    let m = manifest_of(&canonical.bytes)?;
    let manifest_json = serde_json::to_string(&m).map_err(|e| failed("skin manifest", e))?;
    let hash = canonical.address();
    let imported_at = ctx.clock.now_ms_i64();
    let stored = hash.clone();
    let imported_at = db
        .call(move |conn| {
            skins::insert(
                conn,
                &owner,
                &skins::NewSkin {
                    hash: &stored,
                    manifest_json: &manifest_json,
                    bytes: &canonical.bytes,
                    imported_at,
                    origin: skins::Origin::Import,
                },
            )?;
            // A package already held keeps its first import time.
            Ok(skins::list(conn, &owner)?
                .into_iter()
                .find(|r| r.hash == stored)
                .map_or(imported_at, |r| r.imported_at))
        })
        .await
        .map_err(|e| failed("skin not stored", e))?;
    Ok(SkinEntry {
        id: format!("{PKG}{hash}"),
        name: m.name,
        imported_at: Some(imported_at),
        credits: rekindle_skin::skin_tree::brand::credits(m.credits),
        short_targets,
        conforming: short_targets == 0,
    })
}

/// Why a package was not removed inside its transaction.
enum NotRemoved {
    Missing,
    InUse,
}

/// `SkinRemove`: never the identity's skin in use, nor the one on trial.
async fn remove(ctx: &DaemonContext, id: String) -> Answer<SkinLibrary> {
    let Some(SkinId::Package(hash)) = ids::parse(&id) else {
        return Err(not_found(&id));
    };
    let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
    if ctx.skin.trial.current(&owner).is_some_and(|t| t.id == id) {
        return Err(in_use(&id));
    }
    let (hash, skin_id) = (hash.to_owned(), id.clone());
    let done = db
        .call(move |conn| {
            if preferences::skin_choice(conn, &owner)?.skin_id == skin_id {
                return Ok(Err(NotRemoved::InUse));
            }
            Ok(if skins::remove(conn, &owner, &hash)? {
                Ok(())
            } else {
                Err(NotRemoved::Missing)
            })
        })
        .await
        .map_err(|e| failed("skin not removed", e))?;
    match done {
        Ok(()) => list(ctx).await,
        Err(NotRemoved::Missing) => Err(not_found(&id)),
        Err(NotRemoved::InUse) => Err(in_use(&id)),
    }
}

fn in_use(id: &str) -> IpcResponse {
    IpcResponse::error(
        409,
        format!("{id} is the skin in use: choose another first"),
    )
}

/// `SkinSelect`: the identity's skin. A built-in (or the stored skin
/// again) is stored at once; any other library skin goes on trial
/// ("Keep this skin?", [`trial`]) and is stored only when kept.
async fn select(ctx: &DaemonContext, id: String) -> Answer<SkinLibrary> {
    let parsed = ids::parse(&id).ok_or_else(|| not_found(&id))?;
    if matches!(parsed, SkinId::Builtin(_)) && !conform::is_builtin(&id) {
        return Err(not_found(&id));
    }
    let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
    let hash = match parsed {
        SkinId::Package(h) => Some(h.to_owned()),
        SkinId::Builtin(_) => None,
    };
    let (skin_id, who, held) = (id.clone(), owner.clone(), hash.clone());
    let stored = db
        .call(move |conn| {
            if let Some(hash) = held {
                if !skins::contains(conn, &who, &hash)? {
                    return Ok(None);
                }
            }
            Ok(Some(preferences::skin_choice(conn, &who)?.skin_id))
        })
        .await
        .map_err(|e| failed("skin not chosen", e))?
        .ok_or_else(|| not_found(&id))?;
    match hash {
        Some(hash) if stored != skin_id => trial::begin(ctx, skin_id, hash).await?,
        _ => {
            db.call(move |conn| preferences::set_skin_id(conn, &owner, &skin_id).map(|()| owner))
                .await
                .map(|owner| trial::end(ctx, &owner))
                .map_err(|e| failed("skin not chosen", e))?;
            serve::announce(ctx).await?;
        }
    }
    list(ctx).await
}

/// `SkinSetLogin`: a built-in, or a stripped copy of a library package.
async fn set_login(ctx: &DaemonContext, id: String) -> Answer<SkinLibrary> {
    match ids::parse(&id).ok_or_else(|| not_found(&id))? {
        SkinId::Builtin(_) => {
            if !conform::is_builtin(&id) {
                return Err(not_found(&id));
            }
            login::set_builtin(&ctx.root, &id).map_err(|e| failed("login skin", e))?;
        }
        SkinId::Package(hash) => {
            let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
            let hash = hash.to_owned();
            let bytes = db
                .call(move |conn| skins::bytes(conn, &owner, &hash))
                .await
                .map_err(|e| failed("skin unreadable", e))?
                .ok_or_else(|| not_found(&id))?;
            let copy = rekindle_skin::login::strip(&bytes).map_err(|e| failed("login copy", e))?;
            login::set_copy(&ctx.root, &copy).map_err(|e| failed("login skin", e))?;
        }
    }
    serve::announce(ctx).await?;
    list(ctx).await
}

/// The built-ins (the conforming alternate right after Symbiosis), then the
/// library rows, each with its short-target count from the package as
/// served: a library skin's from its bytes, never its stored manifest.
fn entries(rows: Vec<(skins::SkinRow, Option<Vec<u8>>)>) -> Answer<Vec<SkinEntry>> {
    let mut out = Vec::new();
    for pack in &builtin::PACKS {
        let m = manifest_of(pack.bytes)?;
        let id = format!("{}{}", builtin::PREFIX, pack.id);
        let alternate = (id == conform::SOURCE).then(|| m.credits.clone());
        let name = rekindle_skin::skin_tree::brand::name(&m.name);
        out.push(builtin_entry(id, name, m.credits)?);
        if let Some(credits) = alternate {
            out.push(builtin_entry(
                conform::ID.to_owned(),
                conform::NAME.to_owned(),
                credits,
            )?);
        }
    }
    for (row, bytes) in rows {
        let id = format!("{PKG}{}", row.hash);
        let m: SkinManifest =
            serde_json::from_str(&row.manifest_json).map_err(|e| failed("skin manifest", e))?;
        let bytes = bytes.ok_or_else(|| failed("skin unreadable", &id))?;
        let short_targets =
            conform::short_targets_of(&bytes).map_err(|e| failed("skin targets unreadable", e))?;
        out.push(SkinEntry {
            id,
            name: rekindle_skin::skin_tree::brand::name(&m.name),
            imported_at: Some(row.imported_at),
            credits: rekindle_skin::skin_tree::brand::credits(m.credits),
            short_targets,
            conforming: short_targets == 0,
        });
    }
    Ok(out)
}

/// A built-in's entry, its short-target count as served.
fn builtin_entry(
    id: String,
    name: String,
    credits: Option<rekindle_types::dto::skin::SkinCredits>,
) -> Answer<SkinEntry> {
    let short_targets = conform::builtin_short_targets(&id)
        .map_err(|e| failed("skin targets unreadable", e))?
        .ok_or_else(|| not_found(&id))?;
    Ok(SkinEntry {
        id,
        name,
        imported_at: None,
        credits: rekindle_skin::skin_tree::brand::credits(credits),
        short_targets,
        conforming: short_targets == 0,
    })
}

/// `SkinList`: the built-ins, then the library; the choice and login skin.
async fn list(ctx: &DaemonContext) -> Answer<SkinLibrary> {
    let (db, owner) = (ctx.require_db()?, ctx.require_owner()?);
    let trial = ctx.skin.trial.current(&owner);
    let (rows, choice) = db
        .call(move |conn| {
            let mut held = Vec::new();
            for row in skins::list(conn, &owner)? {
                let bytes = skins::bytes(conn, &owner, &row.hash)?;
                held.push((row, bytes));
            }
            Ok((held, preferences::skin_choice(conn, &owner)?))
        })
        .await
        .map_err(|e| failed("skins unreadable", e))?;
    // Counting a package's short targets lays it out: off the async workers.
    let skins_out = rekindle_lifecycle::run_blocking(move || entries(rows))
        .await
        .map_err(|e| failed("skin list task", e))??;
    let login = login::read(&ctx.root).map_err(|e| failed("login skin", e))?;
    Ok(SkinLibrary {
        skins: skins_out,
        active: choice.skin_id,
        login,
        trial,
    })
}
