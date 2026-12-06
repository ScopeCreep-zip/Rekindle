/** The Host returns rows for a live read or its empty-state copy after withdrawal. */
export type CommunityContentRead<T> = T[] | { withdrawn: string };
