import { createStore, onCleanup } from "solid-js";

/** One in-flight read and at most one trailing refresh. Superseded responses
 * (including failures) must not overwrite newer event or navigation state. */
export function createRead<T>(read: () => Promise<T>, apply: (data: T) => void, fail: (error: unknown) => void) {
  let alive = true;
  let running: Promise<void> | undefined;
  let requested = false;
  let epoch = 0;
  function cancel() {
    ++epoch;
    requested = false;
  }
  onCleanup(() => { alive = false; cancel(); });
  async function drain() {
    while (requested && alive) {
      requested = false;
      const at = epoch;
      try {
        const value = await read();
        if (at === epoch && !requested) apply(value);
      } catch (error) {
        if (at === epoch && !requested) fail(error);
      }
    }
    running = undefined;
  }
  function refresh() {
    if (!alive) return Promise.resolve();
    requested = true;
    return running ??= Promise.resolve().then(drain);
  }
  return { refresh, cancel };
}

/** The returned cleanup also covers a listener registered after disposal. */
export function subscribe<T>(listen: (handler: (event: T) => void) => Promise<() => void>,
  receive: (event: T) => void, fail: (error: unknown) => void) {
  let alive = true;
  let stop: (() => void) | undefined;
  void listen(event => { if (alive) receive(event); }).then(dispose => {
    if (alive) stop = dispose;
    else dispose();
  }).catch(error => { if (alive) fail(error); });
  return () => { alive = false; stop?.(); stop = undefined; };
}

/** IPC rows are JSON. Compare replaced rows only, keeping both unchanged
 * objects and the presentation order stable across whole-list refreshes. */
export function createIndex<T extends { id: string }>() {
  const [byId, change] = createStore<Record<string, T>>({}, { shallow: true });
  const [ids, setIds] = createStore<string[]>([]);
  let previous = new Map<string, T>();
  function replace(rows: T[]) {
    const next = new Map(rows.map(row => [row.id, row]));
    const changed: T[] = [];
    for (const row of rows) {
      const current = previous.get(row.id);
      if (current !== row && (!current || JSON.stringify(current) !== JSON.stringify(row))) changed.push(row);
    }
    const removed = [...previous.keys()].filter(id => !next.has(id));
    if (changed.length || removed.length) {
      change(draft => {
        for (const id of removed) delete draft[id];
        for (const row of changed) draft[row.id] = row;
      });
    }
    const order = [...previous.keys()];
    if (order.length !== next.size || rows.some((row, i) => row.id !== order[i])) setIds(() => [...next.keys()]);
    previous = next;
  }
  return { ids, byId, replace, list: () => ids.map(id => byId[id]) };
}
