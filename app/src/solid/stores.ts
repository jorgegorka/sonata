import { createRoot, createSignal, createStore, onCleanup, onSettled } from "solid-js";
import {
  api,
  ofOtherProject,
  projectApi,
  type AppSettings,
  type BotView,
  type Message,
  type Project,
  type ProviderStatus,
  type SessionView,
  type SkillView,
  type Task,
  type ThreadSummary,
  type UiEvent,
  type UsageLimit,
  type Workflow,
  type WorkItem,
} from "../api";
import { conversationOf, initialState, reducer, type Action } from "../state";
import { reloadsSkills } from "../skills";
import { EMPTY_DRAFT, type Draft } from "../drafts";
import { createIndex, createRead, subscribe } from "./resources";

type Fail = (error: unknown) => void;
type Listener = (event: UiEvent) => void;

export function createProjectStore(id: string, fail: Fail, backend = projectApi(id)) {
  const listeners = new Set<Listener>();
  const scoped = {
    ...backend,
    onUiEvent: async (fn: Listener) => {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
  };
  const sessions = createIndex<SessionView>();
  const bots = createIndex<BotView>();
  const threads = createIndex<ThreadSummary>();
  const tasks = createIndex<Task>();
  const workflows = createIndex<Workflow>();
  const items = createIndex<WorkItem>();
  const [loaded, setLoaded] = createSignal(false);
  const [error, setError] = createSignal<unknown>(null);
  const [messages, setMessages] = createStore<Record<string, Message[]>>({}, { shallow: true });
  const [drafts, setDrafts] = createStore<Record<string, Draft>>({});
  let current = initialState;
  let alive = true;
  onCleanup(() => {
    alive = false;
    listeners.clear();
  });

  function updateDraft(key: string, edit: (draft: Draft) => Draft) {
    if (!alive || current.removed.includes(key)) return;
    setDrafts((all) => {
      const next = edit(all[key] ?? EMPTY_DRAFT);
      if (!next.text && !next.files.length) delete all[key];
      else all[key] = next;
    });
  }

  function dispatch(action: Action) {
    if (!alive) return;
    const before = current;
    current = reducer(before, action);
    if (current.sessions !== before.sessions) sessions.replace(current.sessions);
    if (current.bots !== before.bots) bots.replace(current.bots);
    if (current.threads !== before.threads) threads.replace(current.threads);
    if (current.removed !== before.removed) {
      for (const key of current.removed.slice(before.removed.length)) {
        setDrafts((all) => {
          delete all[key];
        });
        setMessages((all) => {
          delete all[key];
        });
      }
    }
    if (current.messages !== before.messages) {
      const event = action.type === "ui_event" ? action.event : undefined;
      const key =
        action.type === "messages_loaded"
          ? action.key
          : event && "message" in event
            ? conversationOf(event.message)
            : null;
      if (key)
        setMessages((all) => {
          all[key] = current.messages[key];
        });
    }
  }

  // Events that arrive during the initial read take precedence over its snapshot.
  let pending: Action[] | undefined;
  const directory = createRead(
    async () => {
      pending = [];
      return Promise.all([backend.listBots(), backend.listSessions(), backend.listBotThreads()]);
    },
    ([botRows, sessionRows, threadRows]) => {
      dispatch({ type: "bots_loaded", bots: botRows.filter((b) => b.project_id === id) });
      dispatch({ type: "sessions_loaded", sessions: sessionRows.filter((s) => s.project_id === id) });
      dispatch({ type: "threads_loaded", threads: threadRows.filter((t) => !current.removed.includes(t.id)) });
      for (const action of pending ?? []) {
        if (action.type === "ui_event" && action.event.type === "session_added") {
          dispatch({ type: "ui_event", event: { ...action.event, type: "session_updated" } });
        } else dispatch(action);
      }
      pending = undefined;
    },
    (e) => {
      pending = undefined;
      fail(e);
    },
  );
  const taskRead = createRead(
    backend.listTasks,
    (rows) => tasks.replace(rows.filter((t) => t.project_id === id)),
    fail,
  );
  const workflowRead = createRead(
    backend.listWorkflows,
    (rows) => workflows.replace(rows.filter((w) => w.project_id === id)),
    fail,
  );
  const work = createRead(
    backend.listWorkItems,
    (rows) => {
      if (!Array.isArray(rows)) throw Error("Invalid task response");
      items.replace(rows.filter((w) => w.project_id === id));
      setLoaded(true);
      setError(null);
    },
    (e) => setError(() => e),
  );
  function refresh() {
    return Promise.all([directory.refresh(), taskRead.refresh(), workflowRead.refresh(), work.refresh()]);
  }
  function receive(event: UiEvent) {
    if (!alive || ofOtherProject(event, id)) return;
    const entity = "session" in event ? event.session : "bot" in event ? event.bot : undefined;
    if (!entity || entity.project_id === id) {
      const action: Action = { type: "ui_event", event };
      if (pending && event.type !== "session_removed") pending.push(action);
      dispatch(action);
    }
    if (event.type === "projects_changed") void refresh();
    if (event.type === "tasks_changed") void taskRead.refresh();
    if (event.type === "workflows_changed") void workflowRead.refresh();
    if (
      [
        "work_items_changed",
        "orchestration_changed",
        "workflow_run_changed",
        "session_added",
        "session_updated",
        "session_removed",
        "session_status",
        "message_added",
        "message_updated",
      ].includes(event.type)
    ) {
      void work.refresh();
    }
    for (const fn of listeners) fn(event);
  }

  // One visible transcript per project. Navigation invalidates both data and errors.
  let conversation: { id: string; thread: boolean } | null = null;
  const history = createRead(
    async () => {
      const key = conversation!;
      const before = new Map(current.messages[key.id]?.map((m) => [m.id, m]));
      const rows = await (key.thread ? backend.getThreadMessages(key.id) : backend.getSessionMessages(key.id));
      return { key, before, rows };
    },
    ({ key, before, rows }) => {
      const live = new Map(current.messages[key.id]?.map((m) => [m.id, m]));
      dispatch({
        type: "messages_loaded",
        key: key.id,
        messages: rows.map((m) => {
          const newer = live.get(m.id);
          return newer && (newer !== before.get(m.id) || JSON.stringify(newer) === JSON.stringify(m)) ? newer : m;
        }),
      });
    },
    fail,
  );
  function openConversation(key: string | null, thread = false) {
    history.cancel();
    conversation = key ? { id: key, thread } : null;
    if (conversation) void history.refresh();
  }
  return {
    id,
    api: scoped,
    sessions,
    bots,
    tasks,
    workflows,
    items,
    threads,
    messages,
    drafts,
    updateDraft,
    receive,
    dispatch,
    refresh,
    openConversation,
    reloadItems: work.refresh,
    reloadTasks: taskRead.refresh,
    reloadWorkflows: workflowRead.refresh,
    loaded,
    error,
  };
}

export type ProjectStore = ReturnType<typeof createProjectStore>;

export function createApplication(fail: Fail, backend = api, scope = projectApi) {
  const projects = createIndex<Project>();
  const skills = createIndex<SkillView>();
  const [settings, setSettings] = createSignal<AppSettings | null>(null);
  const [providers, setProviders] = createSignal<ProviderStatus[] | null>(null);
  const [paused, setPaused] = createSignal(false);
  const [limits, setLimits] = createSignal<UsageLimit[]>([]);
  const [selected, setSelected] = createSignal<ProjectStore | null>(null);
  const stores = new Map<string, { store: ProjectStore; dispose: () => void }>();
  const [ready, setReady] = createSignal(false);
  let activeStore: ProjectStore | null = null;
  let preferred = "default";
  try {
    preferred = localStorage.getItem("sonata.project") ?? preferred;
  } catch {
    /* storage disabled */
  }
  function select(id: string) {
    const store = stores.get(id)?.store ?? null;
    if (activeStore !== store) activeStore?.openConversation(null);
    activeStore = store;
    preferred = store?.id ?? "";
    setSelected(() => store);
    try {
      localStorage.setItem("sonata.project", preferred);
    } catch {
      /* storage disabled */
    }
  }
  const projectsRead = createRead(
    backend.listProjects,
    (rows) => {
      projects.replace(rows);
      const active = rows.filter((p) => !p.archived_at);
      const ids = new Set(active.map((p) => p.id));
      for (const [id, entry] of stores) {
        if (!ids.has(id)) {
          entry.dispose();
          stores.delete(id);
        }
      }
      for (const { id } of active) {
        if (stores.has(id)) continue;
        const entry = createRoot((dispose) => ({ dispose, store: createProjectStore(id, fail, scope(id)) }));
        stores.set(id, entry);
        void entry.store.refresh();
      }
      select(ids.has(preferred) ? preferred : (active[0]?.id ?? ""));
      setReady(true);
    },
    fail,
  );
  const skillsRead = createRead(backend.listSkills, skills.replace, fail);
  const settingsRead = createRead(backend.getSettings, setSettings, fail);
  const providerRead = createRead(backend.detectProviders, setProviders, fail);
  const pausedRead = createRead(backend.getPaused, setPaused, fail);
  const limitRead = createRead(backend.usageLimits, setLimits, fail);
  function receive(event: UiEvent) {
    if (event.type === "projects_changed") void projectsRead.refresh();
    if (reloadsSkills(event)) void skillsRead.refresh();
    if (event.type === "paused") {
      pausedRead.cancel();
      setPaused(event.paused);
    }
    if (event.type === "usage_limits") {
      limitRead.cancel();
      setLimits(event.limits);
    }
    if (event.project_id) stores.get(event.project_id)?.store.receive(event);
    else for (const { store } of stores.values()) store.receive(event);
  }
  onSettled(() => {
    const stop = subscribe(backend.onUiEvent, receive, fail);
    for (const read of [projectsRead, skillsRead, settingsRead, providerRead, pausedRead, limitRead])
      void read.refresh();
    return () => {
      stop();
      for (const entry of stores.values()) entry.dispose();
      stores.clear();
    };
  });
  function needsAttention(id: string) {
    return stores
      .get(id)
      ?.store.sessions.list()
      .some((s) => !s.archived_at && (s.waiting_since || s.status === "needs_attention"));
  }
  return {
    projects,
    storeFor: (id: string) => stores.get(id)?.store,
    selected,
    select,
    ready,
    skills,
    settings,
    providers,
    paused,
    limits,
    receive,
    needsAttention,
    refreshProjects: projectsRead.refresh,
    refreshSkills: skillsRead.refresh,
    refreshSettings: settingsRead.refresh,
    checkProviders: providerRead.refresh,
  };
}
