import { createEffect, createSignal, onCleanup } from "solid-js";

interface QueryState<T> {
  value: T | undefined;
  loading: boolean;
  error: unknown;
}

/** Load an IPC result for a reactive key. Discard responses for a previous key or window. */
export function useHostQuery<K, T>(key: () => K | undefined, load: (key: K) => Promise<T>) {
  const [state, setState] = createSignal<QueryState<T>>({
    value: undefined,
    loading: true,
    error: undefined,
  });
  let request = 0;
  let currentKey: K | undefined;

  async function refresh(): Promise<void> {
    const id = ++request;
    const value = currentKey;
    if (value === undefined) {
      setState({ value: undefined, loading: false, error: undefined });
      return;
    }

    setState((previous) => ({ ...previous, loading: true, error: undefined }));
    try {
      const reply = await load(value);
      if (id === request) setValue(reply);
    } catch (error) {
      if (id === request) {
        setState((previous) => ({ ...previous, loading: false, error }));
      }
    }
  }

  function setValue(value: T): void {
    request += 1;
    setState({ value, loading: false, error: undefined });
  }

  createEffect(key, (value) => {
    currentKey = value;
    setState({ value: undefined, loading: true, error: undefined });
    void refresh();
  });
  onCleanup(() => {
    request += 1;
    currentKey = undefined;
  });

  return {
    value: () => state().value,
    loading: () => state().loading,
    error: () => state().error,
    refresh,
    setValue,
  };
}
