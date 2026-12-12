import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Message, SessionActivity, SessionView, UiEvent } from "../api";
import { createSignal, onSettled } from "solid-js";
import { useProject } from "./context";
import { api } from "../api";
import { subscribe } from "./resources";
import { createActivity } from "./boardModel";

const tauri = vi.hoisted(() => ({
  calls: [] as [string, unknown][],
  hear: null as ((e: { payload: unknown }) => void) | null,
  answers: {} as Record<string, (args: unknown) => Promise<unknown>>,
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args: unknown) => {
    tauri.calls.push([command, args]);
    return tauri.answers[command]?.(args) ?? Promise.resolve([]);
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (_event: string, handler: (e: { payload: unknown }) => void) => {
    tauri.hear = handler;
    return Promise.resolve(() => {});
  },
}));

const s = (id: string, extra: Partial<SessionView> = {}): SessionView => ({
  project_id: "default",
  id,
  bot_id: "b1",
  number: 1,
  title: null,
  provider_session_id: null,
  session_config_version: null,
  opened_by: null,
  created_at: "2026-11-04T09:00:00.000Z",
  last_activity_at: "2026-11-04T09:00:00.000Z",
  archived_at: null,
  waiting_question_id: null,
  waiting_options: [],
  waiting_since: null,
  open_request_id: null,
  seen_at: null,
  status: "idle",
  ...extra,
});
const activity = (id: string, queued = 0): SessionActivity => ({
  session_id: id,
  working_on: null,
  queued,
  question: null,
  last_sent: null,
  cut_off: null,
  last_reply: null,
  last_for_user_at: null,
  run_of: null,
  workflow: null,
});

const called = (command: string) => tauri.calls.filter(([c]) => c === command).map(([, args]) => args);
const hear = (event: UiEvent) => tauri.hear!({ payload: event });
const status = (id: string): UiEvent => ({ type: "session_status", session_id: id, bot_id: "b1", status: "working" });

let dispose: () => void;
let data: ReturnType<typeof createActivity>;
let visibility: DocumentVisibilityState;

let update: undefined | ((sessions: SessionView[], done: boolean) => void);
const host = document.createElement("div");
async function mount(sessions: SessionView[], fail: (e: unknown) => void = () => {}, includeArchived = false) {
  await interact(() => {
    if (update) return update(sessions, includeArchived);
    dispose = mountView(host, () => {
      const project = useProject();
      const [done, setDone] = createSignal(includeArchived);

      update = (rows, done) => {
        project.sessions.replace(rows);
        setDone(done);
      };
      data = createActivity(project, done, fail);
      onSettled(() => subscribe(api.onUiEvent, project.receive, fail));
      return null;
    });
    update!(sessions, includeArchived);
  });
}
async function wait(ms: number) {
  await interact(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

describe("the board's data", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    tauri.calls = [];
    tauri.answers = {};
    tauri.hear = null;
    visibility = "visible";
    Object.defineProperty(document, "visibilityState", { configurable: true, get: () => visibility });
    update = undefined;
  });
  afterEach(async () => {
    await interact(async () => dispose());
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("reads board sessions and ignores events for sessions outside the selected project", async () => {
    tauri.answers.session_activity = (args) =>
      Promise.resolve((args as { sessionIds: string[] }).sessionIds.map((id) => activity(id, 1)));
    await mount([s("a"), s("b", { archived_at: "x" })]);
    expect(called("session_activity")).toEqual([{ sessionIds: ["a"] }]);
    expect(Object.keys(data.activity)).toEqual(["a"]);

    hear(status("a"));
    const message = { sender_session: "a", recipient_session: "c" } as Message;
    hear({ type: "message_added", message });
    await wait(299);
    expect(called("session_activity")).toHaveLength(1);
    await wait(1);
    expect(called("session_activity")).toEqual([{ sessionIds: ["a"] }, { sessionIds: ["a"] }]);
    expect(Object.keys(data.activity).sort()).toEqual(["a"]);
  });

  it("loads done summaries when revealed, reuses them, and never polls their terminals", async () => {
    tauri.answers.session_activity = (args) =>
      Promise.resolve((args as { sessionIds: string[] }).sessionIds.map((id) => activity(id)));
    const sessions = [s("active"), s("done", { archived_at: "x", status: "working" })];
    await mount(sessions);
    expect(called("session_activity")).toEqual([{ sessionIds: ["active"] }]);
    await mount(sessions, undefined, true);
    expect(called("session_activity")).toEqual([{ sessionIds: ["active"] }, { sessionIds: ["done"] }]);
    expect(data.activity.done).toBeDefined();
    await mount(sessions);
    await mount(sessions, undefined, true);
    expect(called("session_activity")).toHaveLength(2);
    await wait(3000);
    expect(
      called("session_glances").every((args) => !(args as { sessionIds: string[] }).sessionIds.includes("done")),
    ).toBe(true);
  });

  it("keeps the newest answer when an older one comes back last", async () => {
    const answers: ((list: SessionActivity[]) => void)[] = [];
    tauri.answers.session_activity = () => new Promise((resolve) => answers.push(resolve));
    await mount([s("a")]);
    hear(status("a"));
    await wait(300);
    // Single-flight reads must suppress the stale answer before starting the trailing read.
    expect(answers).toHaveLength(1);
    await interact(async () => answers[0]([activity("a", 1)]));
    expect(data.activity.a).toBeUndefined();
    expect(answers).toHaveLength(2);
    await interact(async () => answers[1]([activity("a", 2)]));
    expect(data.activity.a.queued).toBe(2);
  });

  it("drops a session the answer leaves out", async () => {
    tauri.answers.session_activity = () => Promise.resolve([activity("a")]);
    await mount([s("a")]);
    expect(data.activity.a).toBeDefined();
    tauri.answers.session_activity = () => Promise.resolve([]);
    hear(status("a"));
    await wait(300);
    expect(data.activity.a).toBeUndefined();
  });

  it("glances at the screens with a running CLI, but not while the window is hidden", async () => {
    tauri.answers.session_glances = () =>
      Promise.resolve([{ session_id: "w", step: "Reading files", background_work: false, tail: null }]);
    await mount([s("w", { status: "working" }), s("o", { status: "offline" })]);
    expect(called("session_glances")).toEqual([{ sessionIds: ["w"] }]);
    expect(data.glances.w.step).toBe("Reading files");

    visibility = "hidden";
    await wait(3000);
    expect(called("session_glances")).toHaveLength(1);
    visibility = "visible";
    await wait(3000);
    expect(called("session_glances")).toHaveLength(2);
  });

  it("keeps the glances it has when a new glance sees the same", async () => {
    const step = (text: string) => [{ session_id: "w", step: text, background_work: false, tail: null }];
    tauri.answers.session_glances = () => Promise.resolve(step("Reading files"));
    await mount([s("w", { status: "working" })]);
    const first = data.glances.w;
    await wait(3000);
    expect(called("session_glances")).toHaveLength(2);
    expect(data.glances.w).toBe(first);
    tauri.answers.session_glances = () => Promise.resolve(step("Running the specs"));
    await wait(3000);
    expect(data.glances.w).not.toBe(first);
    expect(data.glances.w.step).toBe("Running the specs");
  });

  it("a glance that fails only warns; an activity read that fails is reported", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const onError = vi.fn();
    tauri.answers.session_glances = () => Promise.reject(new Error("screen"));
    tauri.answers.session_activity = () => Promise.reject(new Error("store"));
    await mount([s("w", { status: "working" })], onError);
    expect(warn).toHaveBeenCalled();
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onError.mock.calls[0][0]).toEqual(new Error("store"));
  });

  it("notes when a dialog was first seen", async () => {
    await mount([s("d", { status: "needs_attention" }), s("i")]);
    expect(Object.keys(data.attention)).toEqual(["d"]);
  });
});
