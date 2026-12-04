type RecordKey<T> = Extract<keyof T, string>;

function checkedRecordKey<K extends string>(key: K): K {
  if (
    typeof key !== "string" ||
    key === "__proto__" ||
    key === "constructor" ||
    key === "prototype"
  ) {
    throw new TypeError("Store record key violates the backend contract");
  }
  return key;
}

/** Look up an own entry before mutating its value through a store draft. */
export function getRecordEntry<T extends object, K extends RecordKey<T>>(record: T, key: K): T[K] {
  const checkedKey = checkedRecordKey(key);
  // Match ordinary Record indexing: a missing entry reads as undefined.
  return (
    Object.getOwnPropertyDescriptor(record, checkedKey) ? record[checkedKey] : undefined
  ) as T[K];
}

/** Write a validated own entry through the draft's normal reactive setter. */
export function setRecordEntry<T extends object, K extends RecordKey<T>>(
  record: T,
  key: K,
  value: NoInfer<T[K]>
): void {
  // fromEntries constructs an own data property; assign invokes the draft's set trap.
  Object.assign(record, Object.fromEntries([[checkedRecordKey(key), value]]));
}

export function deleteRecordEntry<T extends object, K extends RecordKey<T>>(
  record: T,
  key: K
): void {
  if (!Reflect.deleteProperty(record, checkedRecordKey(key))) {
    throw new TypeError("Cannot delete store record entry");
  }
}
