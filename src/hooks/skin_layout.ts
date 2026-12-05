import { createSignal, flush } from "solid-js";
import { subscribeSkinLayout } from "../ipc/channels";
import { commands } from "../ipc/commands";
import type {
  SkinLayoutKey,
  SkinLayoutSnapshot,
  SkinViewport,
} from "../ipc/commands/dto_skin_tree";

/**
 * This window's layout (ADR 0024, dynamic skins). Native decides from the
 * window's actual allocation whether the skin lays it `authored` (its Xfire
 * layout) or `reflowed` (the same skin's controls in flow), and serves that
 * as a snapshot keyed by surface, document, skin content and geometry
 * revision. The document only checks it: its own viewport must agree with
 * the snapshot (0.5 px, DPR 0.001), else it shows the same skin reflowed
 * until a later snapshot agrees. It never decides a threshold of its own,
 * and it never asks for a resize.
 */
type Mode = SkinLayoutSnapshot["mode"];

const [mode, setMode] = createSignal<Mode>("authored");
const [width, setWidth] = createSignal<number>();

/** The measured viewport paired with the committed layout. */
export function skinLayoutWidth(): number | undefined {
  return width();
}

/** How this window lays its skin now: authored, or reflowed. */
export function skinLayoutMode(): Mode {
  return mode();
}

/** The newest snapshot this window has seen, from the event or a reply. */
let latest: SkinLayoutSnapshot | null = null;
/** The sheet this document has committed; layout-only revisions apply only to it. */
let committedHref: string | null = null;
/** Waiters for a snapshot of a skin content key (an apply in flight). */
const waiters = new Set<() => void>();

/** The viewport-filling, untransformed element's size, and the device pixel ratio. */
export function measureViewport(): SkinViewport {
  const root = document.documentElement;
  return {
    width: root.clientWidth,
    height: root.clientHeight,
    devicePixelRatio: window.devicePixelRatio,
  };
}

/** The mode `snapshot` gives at `viewport`: its own, unless the measurement disagrees. */
export function layoutModeFor(snapshot: SkinLayoutSnapshot, viewport: SkinViewport): Mode {
  const [width, height] = snapshot.viewport;
  const agrees =
    Math.abs(width - viewport.width) <= 0.5 &&
    Math.abs(height - viewport.height) <= 0.5 &&
    Math.abs(snapshot.key.scale - viewport.devicePixelRatio) <= 0.001;
  return agrees ? snapshot.mode : "reflowed";
}

function sameDocument(a: SkinLayoutKey, b: SkinLayoutKey): boolean {
  return a.surfaceIncarnation === b.surfaceIncarnation && a.documentEpoch === b.documentEpoch;
}

/**
 * Whether `next` is newer than the snapshot held (a reply can race the
 * event): a new document or surface, a higher geometry revision, or the
 * same revision for another skin. The same snapshot again is not newer, so
 * an acknowledgement's reply never acknowledges again.
 */
function newer(next: SkinLayoutSnapshot): boolean {
  if (!latest || !sameDocument(next.key, latest.key)) return true;
  const ahead = BigInt(next.key.geometryRevision) - BigInt(latest.key.geometryRevision);
  return ahead > 0n || (ahead === 0n && next.key.skinContentKey !== latest.key.skinContentKey);
}

/** Take `snapshot` if it is newest; a layout-only revision of the committed skin relays out at once. */
function offer(snapshot: SkinLayoutSnapshot | null): void {
  if (!snapshot || !newer(snapshot)) return;
  latest = snapshot;
  for (const wake of waiters) wake();
  if (committedHref === snapshot.key.skinContentKey) relayout(snapshot);
}

/** Lay the committed skin out for `snapshot` (no decode, no relink), then acknowledge it. */
function relayout(snapshot: SkinLayoutSnapshot): void {
  const viewport = measureViewport();
  lay(layoutModeFor(snapshot, viewport), viewport);
  acknowledge(snapshot, viewport);
}

function lay(next: Mode, viewport: SkinViewport): void {
  setWidth(viewport.width);
  setMode(next);
  // Solid 2 queues writes. The frame selector and tree must be committed
  // before we report that this document has laid out the native allocation.
  flush();
}

function acknowledge(snapshot: SkinLayoutSnapshot, viewport: SkinViewport): void {
  void commands
    .skinLayout({ type: "acknowledge", key: snapshot.key, viewport })
    .then(offer)
    .catch((error: unknown) => console.error("Skin layout acknowledgement failed", error));
}

/**
 * The snapshot to commit `href` with: the newest one for that skin
 * content, observed against this document's viewport. Waits for native to
 * serve one (the skin event can arrive first); a reply that advances the
 * revision is measured again before it is used. Null if `signal` aborts.
 */
export async function snapshotFor(
  href: string,
  signal: AbortSignal
): Promise<SkinLayoutSnapshot | null> {
  // The startup layout read can race the skin switch and the window's event
  // subscription. Read the current snapshot before waiting for another push.
  if (!signal.aborted && latest?.key.skinContentKey !== href) {
    const snapshot = await commands.skinLayout({ type: "query" });
    if (!signal.aborted) offer(snapshot);
  }
  for (;;) {
    while (latest?.key.skinContentKey !== href) {
      if (signal.aborted) return null;
      await new Promise<void>((wake) => {
        const done = (): void => {
          waiters.delete(done);
          signal.removeEventListener("abort", done);
          wake();
        };
        waiters.add(done);
        signal.addEventListener("abort", done, { once: true });
      });
    }
    if (signal.aborted) return null;
    const observed = latest;
    const reply = await commands.skinLayout({
      type: "observe",
      key: observed.key,
      viewport: measureViewport(),
    });
    if (signal.aborted) return null;
    if (reply) offer(reply);
    if (
      latest?.key.skinContentKey === href &&
      latest.key.geometryRevision === observed.key.geometryRevision
    ) {
      return latest;
    }
  }
}

/**
 * Commit `snapshot`'s mode with the sheet it was paired with: call inside
 * the same synchronous DOM update as the sheet, shell and title.
 */
export function commitLayout(href: string, snapshot: SkinLayoutSnapshot | null): void {
  committedHref = href;
  const viewport = measureViewport();
  lay(snapshot ? layoutModeFor(snapshot, viewport) : "authored", viewport);
}

/** After the DOM commit: acknowledge the committed snapshot, and catch up a newer revision. */
export function committedLayout(snapshot: SkinLayoutSnapshot | null): void {
  if (!snapshot) return;
  acknowledge(snapshot, measureViewport());
  // A revision that arrived while the commit ran is laid out now (compared
  // by key: the same snapshot from another reply is not a newer one).
  if (latest && !sameKey(latest.key, snapshot.key) && latest.key.skinContentKey === committedHref) {
    relayout(latest);
  }
}

function sameKey(a: SkinLayoutKey, b: SkinLayoutKey): boolean {
  return (
    sameDocument(a, b) &&
    a.skinContentKey === b.skinContentKey &&
    a.geometryRevision === b.geometryRevision &&
    a.scale === b.scale
  );
}

/**
 * Follow this framed window's layout: its snapshot events (registered
 * before the first query, so bootstrap and reload miss none) and its own
 * viewport, whose change is observed against the newest snapshot and can
 * route the same skin to reflow, or back to authored, with no native resize.
 */
export function followSkinLayout(): () => void {
  let stopped = false;
  const unsubscribe = subscribeSkinLayout(offer);
  void commands
    .skinLayout({ type: "query" })
    .then((snapshot) => {
      if (!stopped) offer(snapshot);
    })
    .catch((error: unknown) => console.error("Skin layout query failed", error));
  let observed: { key: SkinLayoutKey; viewport: SkinViewport } | undefined;
  const observeViewport = (): void => {
    const snapshot = latest;
    if (stopped || !snapshot || snapshot.key.skinContentKey !== committedHref) return;
    const viewport = measureViewport();
    const next = layoutModeFor(snapshot, viewport);
    // Commit the measured width even when the presentation stays authored.
    const changedMode = next !== mode();
    if (changedMode || viewport.width !== width()) lay(next, viewport);
    if (changedMode) acknowledge(snapshot, viewport);
    if (
      observed &&
      sameKey(observed.key, snapshot.key) &&
      observed.viewport.width === viewport.width &&
      observed.viewport.height === viewport.height &&
      observed.viewport.devicePixelRatio === viewport.devicePixelRatio
    )
      return;
    observed = { key: snapshot.key, viewport };
    void commands
      .skinLayout({ type: "observe", key: snapshot.key, viewport })
      .then((reply) => {
        if (!stopped) offer(reply);
      })
      .catch((error: unknown) => {
        if (observed?.viewport === viewport) observed = undefined;
        console.error("Skin layout observation failed", error);
      });
  };
  const resized = new ResizeObserver(observeViewport);
  resized.observe(document.documentElement);
  window.addEventListener("resize", observeViewport);
  return () => {
    stopped = true;
    window.removeEventListener("resize", observeViewport);
    resized.disconnect();
    void unsubscribe.then((unlisten) => unlisten());
  };
}
