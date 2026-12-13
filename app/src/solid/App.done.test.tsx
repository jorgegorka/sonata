import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BotView, Message, SessionView, ThreadSummary, UiEvent, WorkItem } from "../api";
import App from "./App";

const tauri = vi.hoisted(() => ({
  calls: [] as [string, unknown][],
  listeners: new Set<(e: { payload: UiEvent }) => void>(),
  answers: {} as Record<string, (args: unknown) => unknown>,
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: unknown) => {
    tauri.calls.push([command, args]);
    return tauri.answers[command]?.(args) ?? null;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (event: string, handler: (e: { payload: UiEvent }) => void) => {
    if (event === "ui-event") tauri.listeners.add(handler);
    return () => tauri.listeners.delete(handler);
  },
}));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: async () => true, open: async () => "/checkout/new" }));
vi.mock("./TerminalView", () => ({
  default: ({ sessionId }: { sessionId: string }) => <div data-terminal-session={sessionId} />,
}));

const NOW = new Date().toISOString();
const OLD = "2026-01-01T00:00:00.000Z";
const bot = (id: string): BotView => ({
  project_id: "default",
  id,
  handle: id,
  display_name: id,
  color: "#4f46e5",
  provider: "claude",
  model: null,
  instructions: "",
  config_version: 1,
  skill_ids: [],
  created_at: OLD,
  updated_at: OLD,
  status: "offline",
});
const session = (id: string, extra: Partial<SessionView> = {}): SessionView => ({
  project_id: "default",
  id,
  bot_id: "master",
  number: 1,
  title: id,
  provider_session_id: null,
  session_config_version: null,
  opened_by: null,
  created_at: OLD,
  last_activity_at: NOW,
  archived_at: null,
  waiting_question_id: null,
  waiting_options: [],
  waiting_since: null,
  open_request_id: null,
  seen_at: null,
  status: "offline",
  ...extra,
});
const message = (id: string): Message => ({
  id: `message-${id}`,
  thread_id: "handoff",
  sender: "master",
  recipient: "worker",
  sender_session: "task",
  recipient_session: "child",
  kind: "text",
  body: `Saved history for ${id}`,
  attachments: [],
  system_code: null,
  system_params: null,
  status: "interrupted",
  chain_id: "chain",
  hop: 0,
  in_reply_to: null,
  created_at: NOW,
  delivered_at: NOW,
  task_id: null,
  task_name: null,
  task_since: null,
  workflow_mark: null,
  workflow_request: false,
});
const thread: ThreadSummary = {
  id: "handoff",
  participant_a: "master",
  participant_b: "worker",
  session_a: "task",
  session_b: "child",
  last_message_at: NOW,
};
const emit = (event: UiEvent) => {
  if (event.type === "session_added" && !sessions.some((s) => s.id === event.session.id)) sessions.push(event.session);
  tauri.listeners.forEach((handler) => handler({ payload: event }));
};
function listWorkItems(args: unknown): WorkItem[] {
  const project = (args as { projectId?: string })?.projectId ?? "default";
  return sessions
    .filter((s) => s.project_id === project && !s.opened_by)
    .map((s) => ({
      id: s.id,
      project_id: s.project_id,
      parent_id: null,
      title: s.title ?? s.id,
      instructions: "Saved work",
      state: s.archived_at ? "done" : "finished",
      outcome: "succeeded",
      primary_session_id: s.id,
      session_ids: sessions.filter((m) => m.id === s.id || m.opened_by === s.id).map((m) => m.id),
      workflow_run_id: null,
      orchestration_id: null,
      execution: null,
      manual_start: false,
      created_at: s.created_at,
      finished_at: s.last_activity_at,
      archived_at: s.archived_at,
      result_message_id: null,
      depends_on: [],
      review_depth: "one",
    }));
}
const called = (command: string) => tauri.calls.filter(([name]) => name === command).map(([, args]) => args);

let dispose: () => void;
let host: HTMLElement;
let sessions: SessionView[];
const column = (name: string) => host.querySelector(`[data-column="${name}"]`)!;
const drawer = () => host.querySelector(".drawer")!;
const titles = (scope: Element) => [...scope.querySelectorAll(".task-title")].map((el) => el.textContent);
function button(label: string, scope: Element = host): HTMLButtonElement {
  const found = [...scope.querySelectorAll("button")].find(
    (b) =>
      b.textContent?.trim() === label ||
      b.getAttribute("aria-label") === label ||
      b.querySelector(".trail-name")?.textContent === label,
  );
  expect(found, `button ${label}`).toBeDefined();
  return found!;
}
const click = (element: HTMLElement) => interact(async () => element.click());
const mount = async () => {
  await interact(async () => (dispose = mountView(host, () => <App />)));
  await click(button("Task board"));
};
function archive(archived_at: string | null) {
  sessions = sessions.map((s) => (s.id === "task" || s.id === "child" ? { ...s, archived_at } : s));
  for (const s of sessions.filter((s) => s.id === "task" || s.id === "child"))
    emit({ type: "session_updated", session: s });
  return ["task", "child"];
}

describe("done tasks on the board", () => {
  beforeEach(() => {
    globalThis.localStorage?.clear();
    tauri.calls = [];
    tauri.listeners.clear();
    sessions = [
      session("task"),
      session("child", { bot_id: "worker", opened_by: "task" }),
      session("Previously done", { archived_at: OLD, last_activity_at: OLD }),
    ];
    tauri.answers = {
      list_projects: () => [
        { id: "default", name: "Default", default_directory: null, default_provider: "claude", archived_at: null },
      ],
      get_settings: () => ({ setup_done: true, language_resolved: "en" }),
      list_bots: () => [bot("master"), bot("worker")],
      project_overview: () => ({ deliveries: [], earlier: [], needs_you: [], waiting: [] }),
      list_work_items: listWorkItems,
      list_sessions: () => sessions,
      list_bot_threads: () => [thread],
      get_paused: () => false,
      usage_limits: () => [],
      detect_providers: () => [],
      list_skills: () => [],
      list_tasks: () => [],
      list_workflows: () => [],
      session_activity: () => [],
      session_glances: () => [],
      get_session_messages: (args) => [message((args as { sessionId: string }).sessionId)],
      get_thread_messages: () => [message("handoff")],
      archive_work_item: (args) => archive((args as { archived: boolean }).archived ? NOW : null),
    };
    host = document.createElement("div");
    document.body.appendChild(host);
  });
  afterEach(async () => {
    await interact(async () => dispose());
    host.remove();
  });

  it("keeps task and selected-session controls distinct in the shared drawer toolbar", async () => {
    sessions = [
      session("task", { status: "working" }),
      session("child", { bot_id: "worker", opened_by: "task", status: "idle" }),
    ];
    tauri.answers.list_work_items = (args) =>
      listWorkItems(args).map((item) => ({ ...item, state: "working", outcome: null }));
    await mount();
    await click(button("task", column("running")));
    const originalDrawer = drawer();
    const toolbar = () => drawer().querySelector(".drawer-toolbar")!;
    const metadata = () => drawer().querySelector(".drawer-session-meta")!;
    expect(drawer().querySelector(".chat-header")).toBeNull();
    expect(metadata().textContent).toContain("@master · Claude Code · Working");
    expect(drawer().querySelector(".task-state")?.textContent).toContain("Task:");
    expect(button("Add subtask", toolbar())).toBeTruthy();
    await click(button("Stop", toolbar()));
    expect(called("stop_turn")).toEqual([{ projectId: "default", sessionId: "task" }]);
    await click(button("Terminal", toolbar()));
    expect(drawer().querySelector("[data-terminal-session]")?.getAttribute("data-terminal-session")).toBe("task");
    await click(button("Hide terminal", toolbar()));
    expect(drawer().querySelector("[data-terminal-session]")).toBeNull();

    await click(button("@worker", drawer()));
    expect(drawer()).toBe(originalDrawer);
    expect(metadata().textContent).toContain("@worker · Claude Code · Idle");
    expect([...toolbar().querySelectorAll("button")].some((b) => b.textContent === "Stop")).toBe(false);
    await interact(async () => emit({ type: "session_updated", session: { ...sessions[1], status: "working" } }));
    await click(button("Stop", toolbar()));
    expect(called("stop_turn").slice(-1)).toEqual([{ projectId: "default", sessionId: "child" }]);
    await click(button("Cancel task", toolbar()));
    expect(called("cancel_work_item")).toEqual([{ projectId: "default", taskId: "task" }]);

    await click(button("Hand-offs", drawer()));
    expect(drawer().querySelector(".drawer-session-meta")).toBeNull();
    expect(drawer().querySelector(".drawer-session-actions")).toBeNull();
    await click(drawer().querySelector<HTMLButtonElement>(".drawer-list button")!);
    expect(drawer()).toBe(originalDrawer);
    expect(drawer().querySelector(".chat-header")).toBeNull();
    expect(metadata().textContent).toContain("You can read it but not write in it.");
    expect(toolbar().querySelector(".panel-toggle")).not.toBeNull();
    expect(toolbar().querySelector(".action-menu")).toBeNull();
    await click(button("@master", drawer()));
    expect(metadata().textContent).toContain("@master");
    await click(button("Open the full chat", drawer()));
    expect(drawer()).toBeNull();
    expect(host.querySelector(".chat-header .avatar")).not.toBeNull();
    expect(button("← Board")).toBeTruthy();
  });

  it("keeps result receipts in the shared drawer and task actions in its toolbar", async () => {
    tauri.answers.list_work_items = (args) =>
      listWorkItems(args).map((item) => (item.id === "task" ? { ...item, result_message_id: "aggregate" } : item));
    tauri.answers.receipt_records = () => [];
    await mount();
    await click(button("task", column("finished")));
    expect(called("receipt_records")).toContainEqual({ projectId: "default", messageId: "aggregate" });
    expect(drawer().querySelector(".drawer-work-details")?.textContent).toContain("No structured receipt attached");
    expect(button("Add subtask", drawer().querySelector(".drawer-toolbar")!)).toBeTruthy();
    expect(
      [...drawer().querySelectorAll("button")].filter((b) => b.textContent?.trim() === "Add subtask"),
    ).toHaveLength(1);

    await click(button("@worker", drawer()));
    expect(drawer().querySelector(".drawer-work-details")?.textContent).toContain("No structured receipt attached");
    expect(button("Add subtask", drawer().querySelector(".drawer-toolbar")!)).toBeTruthy();
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });

  it("renames the selected child session from the drawer menu", async () => {
    tauri.answers.rename_session = (args) => {
      const { sessionId, name } = args as { sessionId: string; name: string };
      const updated = { ...sessions.find((s) => s.id === sessionId)!, title: name };
      sessions = sessions.map((s) => (s.id === sessionId ? updated : s));
      emit({ type: "session_updated", session: updated });
      return updated;
    };
    await mount();
    await click(button("task", column("finished")));
    await click(button("@worker", drawer()));
    const metadata = () => drawer().querySelector(".drawer-session-meta")!;
    expect(metadata().textContent).toContain("child");
    expect(metadata().textContent).toContain("@worker");
    await click(drawer().querySelector<HTMLElement>(".action-menu summary")!);
    await click(button("Rename session", drawer().querySelector(".action-menu")!));
    const input = drawer().querySelector<HTMLInputElement>(".drawer-session-meta input")!;
    expect(document.activeElement).toBe(input);
    await interact(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "Renamed child");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await interact(async () => input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    expect(called("rename_session")).toEqual([{ sessionId: "child", name: "Renamed child" }]);
    expect(drawer().querySelector(".drawer-title")?.textContent).toBe("task");
    expect(drawer().querySelector(".drawer-session-meta input")).toBeNull();
    expect(metadata().textContent).toContain("Renamed child");
    expect(metadata().textContent).toContain("@worker");
  });

  it("marks done, opens read-only member and handoff history, then restores the task", async () => {
    await mount();
    expect(column("done")).toBeNull();
    expect(button("Show done").getAttribute("aria-expanded")).toBe("false");
    expect(titles(column("finished"))).toEqual(["task"]);
    await click(button("Mark done", column("finished")));
    expect(called("archive_work_item")).toEqual([{ projectId: "default", taskId: "task", archived: true }]);
    expect(titles(column("finished"))).toEqual([]);

    await click(button("Show done"));
    expect(button("Hide done").getAttribute("aria-expanded")).toBe("true");
    expect(titles(column("done"))).toEqual(["task", "Previously done"]);
    expect(column("done").querySelector(".board-count")?.textContent).toBe("2");
    expect(column("done").querySelector("details")).toBeNull();
    await click(button("Hide done"));
    expect(column("done")).toBeNull();
    await click(button("Show done"));
    await click(button("task", column("done")));
    expect(drawer().textContent).toContain("Saved history for task");
    expect(drawer().querySelector("textarea")).toBeNull();
    expect(drawer().textContent).not.toContain("Retry");
    expect(drawer().textContent).not.toContain("Mark done");
    await click(button("@worker", drawer()));
    expect(drawer().textContent).toContain("Saved history for child");
    await click(button("Hand-offs", drawer()));
    await click(drawer().querySelector<HTMLButtonElement>(".drawer-list button")!);
    expect(drawer().textContent).toContain("Saved history for handoff");
    expect(drawer().textContent).not.toContain("Retry");

    let finish!: () => void;
    tauri.answers.archive_work_item = () =>
      new Promise((resolve) => {
        finish = () => resolve(archive(null));
      });
    const restore = button("Restore", drawer());
    await click(restore);
    expect(restore.disabled).toBe(true);
    await click(restore);
    expect(called("archive_work_item").filter((args) => !(args as { archived: boolean }).archived)).toEqual([
      { projectId: "default", taskId: "task", archived: false },
    ]);
    await interact(async () => finish());
    expect(drawer()).toBeNull();
    expect(titles(column("done"))).toEqual(["Previously done"]);
    expect(titles(column("finished"))).toEqual(["task"]);
    expect(column("finished").textContent).toContain("@worker");
    expect(called("restart_session")).toEqual([]);
    expect(called("send_message")).toEqual([]);
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });

  it("keeps the done card and allows another attempt when restoring fails", async () => {
    sessions = [session("task", { archived_at: NOW })];
    tauri.answers.archive_work_item = () => Promise.reject(new Error("Restore failed"));
    await mount();
    await click(button("Show done"));
    await click(button("Restore", column("done")));
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("Restore failed");
    expect(titles(column("done"))).toEqual(["task"]);
    expect(button("Restore", column("done")).disabled).toBe(false);
    tauri.answers.archive_work_item = () => archive(null);
    await click(button("Restore", column("done")));
    expect(titles(column("done"))).toEqual([]);
    expect(titles(column("finished"))).toEqual(["task"]);
  });

  it("keeps cancel and start on archived work that is still working or held", async () => {
    sessions = [session("task", { archived_at: NOW, status: "working" }), session("held", { archived_at: NOW })];
    tauri.answers.list_work_items = (args) =>
      listWorkItems(args).map((item) =>
        item.id === "held"
          ? { ...item, state: "pending", manual_start: true, outcome: null }
          : { ...item, state: "working", outcome: null },
      );
    await mount();
    await click(button("Show done"));
    const taskCard = button("task", column("done")).closest("article")!;
    expect(button("Cancel task", taskCard)).toBeTruthy();
    expect([...taskCard.querySelectorAll("button")].some((b) => b.textContent?.trim() === "Add subtask")).toBe(false);
    expect(button("Restore", taskCard)).toBeTruthy();
    await click(button("task", column("done")));
    const toolbar = drawer().querySelector(".drawer-toolbar")!;
    expect(button("Cancel task", toolbar)).toBeTruthy();
    await click(button("Cancel task", toolbar));
    expect(called("cancel_work_item")).toEqual([{ projectId: "default", taskId: "task" }]);
    const held = button("held", column("done")).closest("article")!;
    expect(button("Start", held)).toBeTruthy();
    expect([...held.querySelectorAll("button")].some((b) => b.textContent?.trim() === "Add subtask")).toBe(false);
  });

  it("shows an empty Done column and resets its visibility on a later board visit", async () => {
    sessions = [session("task")];
    await mount();
    await click(button("Show done"));
    expect(column("done").textContent).toContain("Nothing here");
    expect(column("done").querySelector(".board-count")?.textContent).toBe("0");
    await click(button("Archive"));
    await click(button("Tasks"));
    expect(column("done")).toBeNull();
    expect(button("Show done").getAttribute("aria-expanded")).toBe("false");
  });
});

// Project switching exercises the same board and drawer as the completion flow above.
describe("project selection", () => {
  const projects = [
    {
      id: "default",
      name: "Default",
      default_directory: "/checkout/a",
      default_provider: "claude",
      archived_at: null as string | null,
    },
    {
      id: "second",
      name: "Second",
      default_directory: "/checkout/b",
      default_provider: "codex",
      archived_at: null as string | null,
    },
  ];
  beforeEach(() => {
    tauri.calls = [];
    tauri.listeners.clear();
    sessions = [session("First card"), session("Second card", { project_id: "second", bot_id: "second-master" })];
    tauri.answers = {
      get_settings: () => ({ setup_done: true, language_resolved: "en" }),
      list_projects: () => projects,
      list_bots: () => [
        bot("master"),
        { ...bot("second-master"), project_id: "second", handle: "master", provider: "codex" },
      ],
      project_overview: () => ({ deliveries: [], earlier: [], needs_you: [], waiting: [] }),
      list_work_items: listWorkItems,
      list_sessions: () => sessions,
      list_bot_threads: () => [],
      get_paused: () => false,
      usage_limits: () => [],
      detect_providers: () => [],
      list_skills: () => [],
      list_tasks: () => [],
      list_workflows: () => [],
      session_activity: () => [],
      session_glances: () => [],
      get_session_messages: () => [],
    };
    host = document.createElement("div");
    document.body.appendChild(host);
  });
  afterEach(async () => {
    await interact(async () => dispose());
    host.remove();
  });
  async function select(id: string) {
    await interact(async () => {
      const picker = host.querySelector<HTMLSelectElement>('select[aria-label="Project"]')!;
      picker.value = id;
      picker.dispatchEvent(new Event("change", { bubbles: true }));
    });
  }
  it("filters cards and bots, closes the drawer, and keeps background events in their owning project", async () => {
    await mount();
    expect(titles(host)).toEqual(["First card"]);
    await click(button("First card"));
    expect(drawer()).not.toBeNull();
    await select("second");
    expect(drawer()).toBeNull();
    await click(button("Task board"));
    expect(titles(host)).toEqual(["Second card"]);
    expect(called("set_paused")).toEqual([]);
    await interact(async () => emit({ type: "session_added", session: session("Background card") }));
    expect(titles(host)).toEqual(["Second card"]);
    await select("default");
    await click(button("Task board"));
    expect(titles(host)).toContain("Background card");
  });
  it("uses the selected project's provider by default when creating a bot", async () => {
    await mount();
    await select("second");
    await click(button("Bots"));
    await click(button("New bot"));
    const provider = host.querySelector<HTMLSelectElement>("form.editor-page select")!;
    expect(provider.value).toBe("default");
    expect(provider.selectedOptions[0].textContent).toBe("Project default (codex)");
    const name = host.querySelector<HTMLInputElement>("form.editor-page input[required]")!;
    await interact(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(name, "Helper");
      name.dispatchEvent(new Event("input", { bubbles: true }));
    });
    tauri.answers.create_bot = () => ({ ...bot("helper"), project_id: "second", provider: "codex" });
    await interact(async () => {
      host.querySelector("form.editor-page")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
    expect(called("create_bot")).toMatchObject([
      { projectId: "second", input: { display_name: "Helper", provider: null } },
    ]);
  });
  it("hides the selector for one project and keeps creation and restoration reachable", async () => {
    tauri.answers.list_projects = () => [projects[0]];
    await mount();
    expect(host.querySelector('select[aria-label="Project"]')).toBeNull();
    expect(button("Add project")).toBeDefined();
    tauri.answers.list_projects = () => projects.map((p) => ({ ...p, archived_at: NOW }));
    await interact(async () => emit({ type: "projects_changed" }));
    expect(titles(host)).toEqual([]);
    expect(host.textContent).toContain("No active projects");
    expect([...host.querySelectorAll("button")].filter((b) => b.textContent === "Restore project")).toHaveLength(2);
  });
  it("keeps a pending project creation bound to its form without changing a later selection", async () => {
    await mount();
    await click(button("Add project"));
    const name = host.querySelector<HTMLInputElement>("dialog form input[required]")!;
    await interact(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(name, "New project");
      name.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click(button("Choose…"));
    let finish!: () => void;
    const created = { ...projects[0], id: "third", name: "New project", default_directory: "/checkout/new" };
    tauri.answers.create_project = () =>
      new Promise((resolve) => {
        finish = () => resolve(created);
      });
    await interact(async () => {
      host.querySelector("dialog form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
    expect(called("create_project")).toEqual([
      { input: { name: "New project", default_directory: "/checkout/new", default_provider: "claude" } },
    ]);
    await select("second");
    tauri.answers.list_projects = () => [...projects, created];
    await interact(async () => finish());
    expect(host.querySelector<HTMLSelectElement>('select[aria-label="Project"]')?.value).toBe("second");
    await click(button("Task board"));
    expect(titles(host)).toEqual(["Second card"]);
  });
  it("reopens project creation from the global action after dismissing it", async () => {
    await mount();
    await click(button("Add project"));
    expect(host.querySelector("dialog")?.open).toBe(true);
    await interact(async () => host.querySelector("dialog")!.dispatchEvent(new Event("cancel", { cancelable: true })));
    expect(host.querySelector("dialog")).toBeNull();
    await click(button("Add project"));
    expect(host.querySelector("dialog")?.open).toBe(true);
  });
  it("shows archive failures and can archive the last active project then restore it", async () => {
    let items = [projects[0]];
    tauri.answers.list_projects = () => items;
    tauri.answers.archive_project = () => Promise.reject({ code: "projectActiveWork", params: {} });
    await mount();
    await click(button("Manage projects"));
    await click(button("Archive project"));
    expect(host.querySelector('[role="alert"]')).not.toBeNull();
    expect(called("archive_project")).toEqual([{ projectId: "default" }]);
    tauri.answers.archive_project = () => {
      items = items.map((p) => ({ ...p, archived_at: NOW }));
      return items[0];
    };
    await click(button("Archive project"));
    expect(host.textContent).toContain("No active projects");
    tauri.answers.restore_project = () => {
      items = [projects[0]];
      return items[0];
    };
    await click(button("Restore project"));
    expect(called("restore_project")).toEqual([{ projectId: "default" }]);
    await click(button("Task board"));
    expect(titles(host)).toEqual(["First card"]);
  });
});
