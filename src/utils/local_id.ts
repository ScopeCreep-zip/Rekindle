/** The next id for a message row this window made and the database has not
 *  numbered. It counts up from the lowest safe integer, so it never meets a
 *  database row (positive) or a history gap's marker (minus its sequence
 *  number), and says nothing about when. */
let next = Number.MIN_SAFE_INTEGER;

export function localMessageId(): number {
  return next++;
}
