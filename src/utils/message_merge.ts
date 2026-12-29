import { comparePlaces } from "../ipc/commands/dto_history";
import type { Message } from "../stores/chat.store";

/** The Host's order. A row the window drew itself has no place yet and stands
 *  after every row that has one, in the order it was drawn. */
export function byPlace(a: Message, b: Message): number {
  if (a.place && b.place) return comparePlaces(a.place, b.place);
  return (a.place ? 0 : 1) - (b.place ? 0 : 1);
}

/** `rows`, in the Host's order, with a row that arrived live put where its
 *  history will list it. */
export function insertByPlace(rows: Message[], row: Message): Message[] {
  return [...rows, row].sort(byPlace);
}

/** Whether both rows show one thing: a message, by its id, or a gap marker,
 *  which has none, by its author and where it ends. */
function sameRow(a: Message, b: Message): boolean {
  if (a.serverMessageId !== undefined || b.serverMessageId !== undefined)
    return a.serverMessageId === b.serverMessageId;
  if (a.historyGapThrough !== undefined)
    return a.historyGapThrough === b.historyGapThrough && a.senderId === b.senderId;
  return a.place !== undefined && b.place !== undefined && comparePlaces(a.place, b.place) === 0;
}

/**
 * A page of history joined with the list it lands on (plan CP1), for channels,
 * threads, DMs and groups. The page is the Host's stored rows when the read
 * began, so a row it cannot have seen stays: one of ours the Host has not
 * placed yet, or one after the page's newest (an echo or a post that arrived
 * while the read was in flight). A row before the page's oldest is history the
 * page did not reach (earlier scrollback), and stays. Only a row inside the
 * page's range that the page lacks was removed, and goes. A row `newerThanRead`
 * names (its admission changed after the read began) keeps the store's version.
 */
export function mergeRead(
  existing: Message[],
  read: Message[],
  newerThanRead: (m: Message) => boolean = () => false
): Message[] {
  // An empty page has no range: nothing it holds replaces or removes a row.
  const oldest = read[0]?.place;
  const newest = read[read.length - 1]?.place;
  if (!oldest || !newest) return existing;
  const kept = existing.filter((held) => {
    if (newerThanRead(held)) return true;
    if (read.some((m) => sameRow(m, held))) return false;
    return (
      !held.place ||
      comparePlaces(held.place, oldest) < 0 ||
      comparePlaces(held.place, newest) > 0
    );
  });
  const fresh = read.filter((m) => !kept.some((held) => sameRow(m, held)));
  return [...kept, ...fresh].sort(byPlace);
}
