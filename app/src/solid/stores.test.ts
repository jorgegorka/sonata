import { createEffect, createRoot, flush } from "solid-js";
import { afterEach, expect, test, vi } from "vitest";
import { api, type Message, type Project, type SessionView, type UiEvent } from "../api";
import { createIndex, createRead, subscribe } from "./resources";
import { createApplication, createProjectStore } from "./stores";

const cleanups: (() => void)[] = [];
function mount<T>(create: () => T) {
  return createRoot(dispose => { cleanups.push(dispose); return create(); });
}
afterEach(() => {
  for (const dispose of cleanups.splice(0)) dispose();
  window.localStorage?.clear();
});
const tick = async () => { await new Promise(resolve => setTimeout(resolve, 0)); flush(); };
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => { resolve = done; });
  return { promise, resolve };
}
const session = (id: string, project_id = "a") => ({ id, project_id, status: "offline" } as SessionView);
const message = (id: string, body = id) => ({ id, body, sender: "user", recipient_session: "s", thread_id: "t" } as Message);
const mock = () => ({
  ...api, listWorkItems: vi.fn(async () => []), listBots: async () => [], listSessions: async () => [],
  listBotThreads: async () => [], listWorkflows: async () => [], listTasks: async () => [],
});

test("refresh preserves row identity and invalidates only touched selectors", () => {
  const calls = vi.fn();
  const index = mount(() => {
    const rows = createIndex<SessionView>();
    createEffect(() => rows.byId.a?.title, calls);
    return rows;
  });
  index.replace([session("a"), session("b")]); flush();
  const a = index.byId.a;
  calls.mockClear();
  index.replace([{ ...session("b"), title: "edit" }, session("a")]); flush();
  expect(index.byId.a).toBe(a);
  expect([...index.ids]).toEqual(["b", "a"]);
  expect(calls).not.toHaveBeenCalled();
  index.replace([session("b")]); flush();
  expect(index.byId.a).toBeUndefined();
  expect(calls).toHaveBeenCalledTimes(1);
});

test("coalesces overlapping reads, suppresses stale results and cancels pending callbacks", async () => {
  const first = deferred<number>(), second = deferred<number>();
  const load = vi.fn().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
  const apply = vi.fn(), fail = vi.fn();
  const read = mount(() => createRead(load, apply, fail));
  const result = read.refresh();
  await tick();
  void read.refresh(); void read.refresh();
  expect(load).toHaveBeenCalledTimes(1);
  first.resolve(1); await tick();
  expect(load).toHaveBeenCalledTimes(2);
  expect(apply).not.toHaveBeenCalled();
  cleanups.pop()!();
  second.resolve(2); await result;
  expect(apply).not.toHaveBeenCalled();
  expect(fail).not.toHaveBeenCalled();
});

test("late listener registration cannot leak or deliver callbacks after disposal", async () => {
  const stop = vi.fn(), receive = vi.fn();
  const listen = vi.fn(async (_handler: (event: number) => void) => stop);
  const dispose = subscribe<number>(listen, receive, vi.fn());
  dispose();
  listen.mock.calls[0][0](1);
  await tick();
  expect(stop).toHaveBeenCalledTimes(1);
  expect(receive).not.toHaveBeenCalled();
});

test("scoped events stay local and global events reach both stores through one subscription", async () => {
  const stop = vi.fn(), fail = vi.fn();
  const listen = vi.fn(async (_handler: (event: UiEvent) => void) => stop);
  const a = mock(), b = mock();
  const backend = {
    ...api, onUiEvent: listen, listSkills: async () => [], usageLimits: async () => [],
    getSettings: vi.fn().mockResolvedValue({ setup_done: true }), getPaused: async () => false,
    detectProviders: async () => [], listProjects: async () => [{ id: "a" }, { id: "b" }] as Project[],
  };
  const app = mount(() => createApplication(fail, backend, id => id === "a" ? a : b));
  flush(); await tick();
  expect(listen).toHaveBeenCalledTimes(1);
  expect(fail.mock.calls).toEqual([]);
  expect(app.selected()?.id).toBe("a");
  const receive = listen.mock.calls[0][0];
  receive({ type: "session_added", session: session("s", "b"), project_id: "b" });
  await tick();
  expect(app.selected()?.sessions.list()).toEqual([]);
  expect(a.listWorkItems).toHaveBeenCalledTimes(1);
  app.select("b"); flush();
  expect(app.selected()?.sessions.byId.s.id).toBe("s");
  receive({ type: "work_items_changed", project_id: null });
  await tick();
  receive({ type: "tasks_changed" });
  await tick();
  expect(a.listWorkItems).toHaveBeenCalledTimes(2);
  expect(b.listWorkItems).toHaveBeenCalledTimes(3);
  cleanups.pop()!();
  expect(stop).toHaveBeenCalledTimes(1);
});

test("message snapshots retain newer events in server order and ignore removed conversations", async () => {
  const first = deferred<Message[]>(), second = deferred<Message[]>();
  const backend = { ...mock(), getSessionMessages: vi.fn().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise) };
  const store = mount(() => createProjectStore("a", vi.fn(), backend));
  store.openConversation("s"); await tick();
  store.receive({ type: "message_updated", message: message("2", "fresh") });
  store.receive({ type: "message_added", message: message("3") });
  first.resolve([message("1"), message("2")]); await tick();
  expect(store.messages.s.map(m => m.body)).toEqual(["1", "fresh", "3"]);
  store.openConversation("s"); await tick();
  store.updateDraft("s", () => ({ text: "hello", files: ["file"] }));
  store.receive({ type: "session_removed", session_id: "s", bot_id: "b", thread_ids: ["t"] });
  store.updateDraft("s", () => ({ text: "late", files: [] }));
  second.resolve([message("1")]); await tick();
  expect(store.messages.s).toBeUndefined();
  expect(store.drafts.s).toBeUndefined();
});

test("ignores transcript completion after navigation and keeps synchronous draft edits independent", async () => {
  const history = deferred<Message[]>();
  const store = mount(() => createProjectStore("a", vi.fn(), { ...mock(), getSessionMessages: () => history.promise }));
  store.openConversation("s"); await tick();
  store.openConversation(null);
  history.resolve([message("1")]);
  store.updateDraft("s", d => ({ ...d, text: "a" }));
  store.updateDraft("s", d => ({ ...d, files: ["test"] }));
  await tick();
  expect(store.messages.s).toBeUndefined();
  expect(store.drafts.s).toEqual({ text: "a", files: ["test"] });
});

test("late directory snapshots cannot undo live status changes or reintroduce deleted sessions", async () => {
  const list = deferred<SessionView[]>();
  const store = mount(() => createProjectStore("a", vi.fn(), { ...mock(), listSessions: () => list.promise }));
  const loaded = store.refresh();
  await tick();
  store.receive({ type: "session_status", session_id: "s", bot_id: "b", status: "working" });
  store.receive({ type: "session_removed", session_id: "other", bot_id: "b", thread_ids: [] });
  list.resolve([session("s"), session("other")]);
  await loaded;
  flush();
  expect([...store.sessions.ids]).toEqual(["s"]);
  expect(store.sessions.byId.s.status).toBe("working");
});
