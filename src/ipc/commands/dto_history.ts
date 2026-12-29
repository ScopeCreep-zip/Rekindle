// Where a message stands and how history is paged
// (`rekindle_types::history_place`, `epoch` and `hybrid_time`).

/** When a message was written, as every member orders it (`HybridTime`). */
export interface HybridTime {
  wallMs: number;
  /** Tells apart times within one millisecond. */
  tick: number;
}

/** A number in one author's stream, with the epoch it was given in. */
export interface StreamPlace {
  epoch: number;
  seq: number;
}

/** A message's place in its conversation's one order. */
export interface HistoryPlace {
  time: HybridTime;
  /** The sender's key or pseudonym, hex. */
  author: string;
  /** Null for a row that is only ours (a gap marker, a timer notice). */
  streamPlace: StreamPlace | null;
  /** The local row; 0 where there is none. */
  row: number;
}

/** What an older page is asked for with: the oldest message shown, and the
 *  epoch of the page it came in. */
export interface HistoryCursor {
  epoch: number;
  place: HistoryPlace;
}

/** The answer to a request for history. On `reset` the cursor is from a
 *  history this Host does not hold: drop the rows and load the newest page. */
export type HistoryPage<T> =
  | { status: "messages"; epoch: number; messages: T[] }
  | { status: "reset" };

/** The rows of the newest page, which is asked for without a cursor and so is
 *  never a reset. */
export function newestOf<T>(page: HistoryPage<T>): { epoch: number; messages: T[] } {
  if (page.status === "reset") throw new Error("the Host reset a page asked for with no cursor");
  return page;
}

/** The Host's order (`HistoryPlace`'s derived `Ord`): time, author, the place
 *  in the author's stream with none first, then the row. */
export function comparePlaces(a: HistoryPlace, b: HistoryPlace): number {
  return (
    a.time.wallMs - b.time.wallMs ||
    a.time.tick - b.time.tick ||
    (a.author < b.author ? -1 : a.author > b.author ? 1 : 0) ||
    (a.streamPlace?.epoch ?? -1) - (b.streamPlace?.epoch ?? -1) ||
    (a.streamPlace?.seq ?? -1) - (b.streamPlace?.seq ?? -1) ||
    a.row - b.row
  );
}
