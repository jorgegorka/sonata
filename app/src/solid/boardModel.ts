import { createEffect, createMemo, createStore, mapArray, onCleanup, onSettled, type Accessor } from "solid-js";
import type { Glance, SessionActivity, UsageLimit, WorkItem } from "../api";
import { ACTIVITY_BATCH_MS, GLANCE_MS, activityTargets, glanceTargets, noteAttention } from "../board";
import { taskExecution, taskProgress } from "../workItems";
import { isArchived } from "../state";
import type { ProjectStore } from "./stores";
import { subscribe } from "./resources";

function group(rows: WorkItem[], keys: (item: WorkItem) => string[]) {
  const groups = new Map<string, string[]>();
  for (const row of rows) {
    for (const id of keys(row)) {
      const bucket = groups.get(id) ?? [];
      bucket.push(row.id);
      groups.set(id, bucket);
    }
  }
  return groups;
}

export function createBoardModel(
  project: ProjectStore,
  paused: Accessor<boolean>,
  limits: Accessor<UsageLimit[]>,
  data: ReturnType<typeof createActivity>,
  compute = taskExecution,
) {
  const { sessions, bots, items } = project;
  const relations = createMemo(() => {
    const rows = items.list();
    return {
      children: group(rows, (row) => (row.parent_id ? [row.parent_id] : [])),
      dependents: group(rows, (row) => row.depends_on),
      owners: group(rows, (row) => row.session_ids),
    };
  });
  const provider = (botId: string) => bots.byId[botId]?.provider;
  const rows = mapArray(
    () => [...items.ids],
    (id) => {
      const item = () => items.byId[id];
      const children = createMemo(() => (relations().children.get(id) ?? []).map((key) => items.byId[key]));
      const progress = createMemo(() => taskProgress(id, children()));
      const execution = createMemo(() => {
        const row = item();
        if (!row) return null;
        const members = row.session_ids.map((key) => sessions.byId[key]).filter(Boolean);
        return compute(row, {
          sessions: members,
          activity: data.activity,
          glances: data.glances,
          attentionSince: data.attention,
          paused: paused(),
          limits: limits(),
          providers: Object.fromEntries(members.map((s) => [s.bot_id, provider(s.bot_id)])),
        });
      });
      const status = createMemo(() => {
        const row = item();
        if (!row || row.archived_at) return "done";
        if (row.state === "pending") return "pending";
        return execution()?.column ?? (row.state === "working" ? "running" : row.state);
      });
      return { id, item, execution, status, children, progress };
    },
  );
  const byId = createMemo(() => new Map(rows().map((row) => [row.id, row])));
  const forSession = (id: string) => byId().get(relations().owners.get(id)?.[0] ?? "");
  return { rows, byId, relations, forSession };
}

export type BoardRow = ReturnType<ReturnType<typeof createBoardModel>["rows"]>[number];

export function createActivity(project: ProjectStore, showDone: Accessor<boolean>, fail: (e: unknown) => void) {
  const { api, sessions } = project;
  const [activity, setActivity] = createStore<Record<string, SessionActivity>>({});
  const [glances, setGlances] = createStore<Record<string, Glance>>({});
  const [attention, setAttention] = createStore<Record<string, string>>({});
  const pending = new Set<string>();
  let known = new Set<string>();
  let disposed = false,
    reading = false,
    polling = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  async function drain() {
    if (reading || disposed) return;
    reading = true;
    try {
      while (pending.size && !disposed) {
        const ids = [...pending].filter((id) => sessions.byId[id]);
        pending.clear();
        if (!ids.length) break;
        try {
          const rows = await api.sessionActivity(ids);
          if (disposed) return;
          const byId = new Map(rows.map((row) => [row.session_id, row]));
          setActivity((draft) => {
            for (const id of ids) {
              if (pending.has(id) || !known.has(id)) continue;
              const row = byId.get(id);
              if (!row) delete draft[id];
              else if (JSON.stringify(draft[id]) !== JSON.stringify(row)) draft[id] = row;
            }
          });
        } catch (e) {
          if (!disposed) fail(e);
        }
      }
    } finally {
      reading = false;
    }
  }
  createEffect(
    () => ({ all: sessions.list(), archived: showDone() }),
    ({ all, archived }) => {
      const next = new Set(all.filter((s) => archived || !isArchived(s)).map((s) => s.id));
      for (const id of next) if (!known.has(id) && !activity[id]) pending.add(id);
      setActivity((draft) => {
        for (const id of Object.keys(draft)) if (!sessions.byId[id]) delete draft[id];
      });
      known = next;
      setAttention((draft) => noteAttention(draft, all, new Date().toISOString()));
      void drain();
    },
  );
  async function poll() {
    if (polling || disposed || document.visibilityState === "hidden") return;
    polling = true;
    try {
      const ids = glanceTargets(sessions.list());
      const rows = ids.length ? await api.sessionGlances(ids) : [];
      if (disposed) return;
      const next = new Map(rows.map((row) => [row.session_id, row]));
      setGlances((draft) => {
        for (const id of Object.keys(draft)) if (!next.has(id)) delete draft[id];
        for (const [id, row] of next) {
          if (known.has(id) && JSON.stringify(draft[id]) !== JSON.stringify(row)) draft[id] = row;
        }
      });
    } catch (error) {
      if (!disposed) console.warn("Could not read session screens", error);
    } finally {
      polling = false;
    }
  }
  createEffect(
    createMemo(() => sessions.ids.length > 0),
    (hasSessions) => {
      if (hasSessions) void poll();
    },
  );
  onCleanup(() => {
    disposed = true;
    pending.clear();
    clearTimeout(timer);
  });
  onSettled(() => {
    const stop = subscribe(
      api.onUiEvent,
      (event) => {
        for (const id of activityTargets(event)) if (known.has(id)) pending.add(id);
        if (pending.size && timer === undefined) {
          timer = setTimeout(() => {
            timer = undefined;
            void drain();
          }, ACTIVITY_BATCH_MS);
        }
      },
      fail,
    );
    const interval = setInterval(poll, GLANCE_MS);
    return () => {
      stop();
      clearInterval(interval);
    };
  });
  return { activity, glances, attention };
}
