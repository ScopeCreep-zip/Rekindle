import type { HistoryCursor } from "../ipc/commands/dto_history";
import type { Message } from "./chat.store";

/** The epoch of the last page each channel was read in. Nothing renders it. */
const epochs = new Map<string, number>();

export function rememberHistoryEpoch(conversation: string, epoch: number): void {
  epochs.set(conversation, epoch);
}

/** The cursor of the page before the oldest of `rows` (in the Host's order);
 *  undefined while no row the Host placed is held. */
export function cursorBefore(conversation: string, rows: Message[]): HistoryCursor | undefined {
  const epoch = epochs.get(conversation);
  const place = rows.find((m) => m.place)?.place;
  return epoch !== undefined && place ? { epoch, place: { ...place } } : undefined;
}
