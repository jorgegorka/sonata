import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BotView, NewWorkItem, SessionView, UiEvent, WorkItem } from "../api";
import App from "./App";

const bridge = vi.hoisted(() => ({
  calls: [] as [string, unknown][],
  answers: {} as Record<string, (args: any) => unknown>,
  listeners: new Set<(event: { payload: UiEvent }) => void>(),
  picked: ["/tmp/report.txt"],
  ask: vi.fn<(...args: unknown[]) => Promise<boolean>>(),
  drop: null as ((event: { payload: { type: string; paths: string[] } }) => void) | null,
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (name: string, args: unknown) => {
    bridge.calls.push([name, args]);
    return bridge.answers[name]?.(args) ?? null;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, listener: (e: { payload: UiEvent }) => void) => {
    if (name === "ui-event") bridge.listeners.add(listener);
    return () => bridge.listeners.delete(listener);
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: bridge.ask, open: async () => bridge.picked }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (listener: typeof bridge.drop) => {
      bridge.drop = listener;
      return () => {
        if (bridge.drop === listener) bridge.drop = null;
      };
    },
  }),
}));

const bot = (id: string, project_id = "default"): BotView => ({
  id,
  project_id,
  handle: id,
  display_name: id,
  color: "#456789",
  provider: "claude",
  model: null,
  instructions: "",
  config_version: 1,
  skill_ids: [],
  created_at: "t",
  updated_at: "t",
  status: "offline",
});
const item = (id: string, project_id = "default"): WorkItem => ({
  id,
  project_id,
  parent_id: null,
  title: id,
  instructions: "Work",
  state: "pending",
  outcome: null,
  primary_session_id: null,
  session_ids: [],
  workflow_run_id: null,
  orchestration_id: null,
  execution: null,
  manual_start: true,
  created_at: "2026-11-27T12:00:00Z",
  finished_at: null,
  archived_at: null,
  result_message_id: null,
  depends_on: [],
  review_depth: "one",
});
const workflow = {
  id: "flow",
  project_id: "default",
  name: "Review",
  when_to_use: "",
  def: {
    version: 1,
    start: "first",
    steps: [
      {
        id: "first",
        name: "Review",
        bot_id: "worker",
        instructions: "Review",
        arrows: [],
        automatic_child_review: false,
      },
    ],
    start_pos: null,
    done_pos: null,
  },
  created_at: "t",
  updated_at: "t",
};
let dispose: () => void, host: HTMLElement, items: WorkItem[];
const calls = (name: string) => bridge.calls.filter(([command]) => command === name).map(([, args]) => args);
const form = () => host.querySelector<HTMLFormElement>(".work-form")!;
const dialog = () => host.querySelector<HTMLDialogElement>("dialog.task-dialog")!;
const cancel = () => interact(async () => dialog().dispatchEvent(new Event("cancel", { cancelable: true })));
const key = (value: string, modifiers: KeyboardEventInit = {}) =>
  interact(async () => {
    form()
      .querySelector("textarea")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: value, bubbles: true, cancelable: true, ...modifiers }));
  });
function button(text: string): HTMLButtonElement {
  const found = [...host.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === text || b.getAttribute("aria-label") === text,
  );
  expect(found, text).toBeDefined();
  return found!;
}
const click = (element: HTMLElement) => interact(async () => element.click());
const cards = () => [...host.querySelectorAll<HTMLButtonElement>(".bot-card")];
const card = (name: string) => cards().find((button) => button.querySelector("strong")?.textContent === name)!;
const botForm = () => host.querySelector<HTMLFormElement>("form.editor-page")!;
const submitBot = () =>
  interact(async () => botForm().dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
const emit = (event: UiEvent) =>
  interact(async () => {
    bridge.listeners.forEach((fn) => fn({ payload: event }));
  });
const mount = async () => {
  await interact(async () => (dispose = mountView(host, () => <App />)));
  await click(button("Task board"));
};
async function fill(element: HTMLInputElement | HTMLTextAreaElement, value: string) {
  await interact(async () => {
    Object.getOwnPropertyDescriptor(
      element instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype,
      "value",
    )!.set!.call(element, value);
    element.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function project(id: string) {
  await interact(async () => {
    const select = host.querySelector<HTMLSelectElement>('select[aria-label="Project"]')!;
    select.value = id;
    select.dispatchEvent(new Event("change", { bubbles: true }));
  });
}
const refresh = () =>
  interact(async () => {
    bridge.listeners.forEach((fn) => fn({ payload: { type: "work_items_changed", project_id: null } }));
  });
const deferred = <T,>() => {
  let resolve!: (value: T) => void, reject!: (error: Error) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
};

beforeEach(() => {
  globalThis.localStorage?.clear();
  items = [];
  bridge.calls = [];
  bridge.listeners.clear();
  bridge.picked = ["/tmp/report.txt"];
  bridge.ask.mockReset().mockResolvedValue(true);
  bridge.answers = {
    get_settings: () => ({ setup_done: true, language_resolved: "en" }),
    list_projects: () =>
      ["default", "second"].map((id) => ({
        id,
        name: id,
        default_directory: null,
        default_provider: "claude",
        archived_at: null,
      })),
    list_bots: () => [bot("master"), bot("worker"), bot("second-worker", "second")],
    list_sessions: () => [],
    list_bot_threads: () => [],
    get_paused: () => false,
    usage_limits: () => [],
    detect_providers: () => [],
    list_skills: () => [],
    list_tasks: () => [],
    list_workflows: () => [workflow],
    session_activity: () => [],
    session_glances: () => [],
    project_overview: () => ({ deliveries: [], earlier: [], needs_you: [], waiting: [] }),
    list_work_items: ({ projectId }: { projectId: string }) => items.filter((w) => w.project_id === projectId),
    create_work_item: ({ input, projectId }: { input: NewWorkItem; projectId: string }) => {
      const created = {
        ...item("created", projectId),
        parent_id: input.parent_id,
        title: input.title || input.instructions,
      };
      items.push(created);
      return created;
    },
    create_bot: () => bot("new-bot"),
  };
  host = document.createElement("div");
  document.body.append(host);
});
afterEach(async () => {
  await interact(async () => dispose());
  host.remove();
});

describe("bot management", () => {
  it("opens each bot's existing editor from its card and returns to the directory", async () => {
    await mount();
    await click(button("Bots"));
    expect(cards().map((button) => button.querySelector("strong")?.textContent)).toEqual(["master", "worker"]);
    for (const name of ["worker", "master"]) {
      await click(card(name));
      expect(botForm().querySelector("input")?.value).toBe(name);
      expect(button("Bots").getAttribute("aria-current")).toBe("page");
      expect(dialog()).toBeNull();
      await click(button("Cancel"));
      expect(card(name)).toBeDefined();
    }
    expect(calls("create_work_item")).toEqual([]);
    expect(calls("send_message")).toEqual([]);
  });

  it("creates a bot from the directory and returns to its card without starting a task", async () => {
    await mount();
    await click(button("Bots"));
    await click(button("New bot"));
    expect(button("Bots").getAttribute("aria-current")).toBe("page");
    await fill(botForm().querySelector("input")!, "new-bot");
    await submitBot();
    expect(card("new-bot")).toBeDefined();
    expect(calls("create_bot")).toMatchObject([{ projectId: "default", input: { display_name: "new-bot" } }]);
    expect(dialog()).toBeNull();
    expect(calls("create_work_item")).toEqual([]);
    expect(calls("send_message")).toEqual([]);
  });

  it("updates a bot's card after saving its settings", async () => {
    bridge.answers.update_bot = ({ botId, input }) => ({ ...bot(botId), ...input });
    await mount();
    await click(button("Bots"));
    await click(card("worker"));
    await fill(botForm().querySelector("input")!, "Renamed worker");
    await click(button("Save changes"));
    expect(card("Renamed worker")?.textContent).toContain("@worker");
    expect(calls("update_bot")).toMatchObject([
      { projectId: "default", botId: "worker", input: { display_name: "Renamed worker" } },
    ]);
  });

  it("supports cancelling first-bot creation and deleting the last bot", async () => {
    bridge.answers.list_bots = () => [];
    await mount();
    await click(button("Bots"));
    expect(host.textContent).toContain("No bots in this project yet.");
    await click(button("New bot"));
    await click(button("Cancel"));
    expect(host.textContent).toContain("No bots in this project yet.");
    await click(button("New bot"));
    await fill(botForm().querySelector("input")!, "new-bot");
    await submitBot();
    await click(card("new-bot"));
    bridge.ask.mockResolvedValueOnce(false);
    await click(button("Delete bot"));
    expect(botForm()).not.toBeNull();
    expect(calls("delete_bot")).toEqual([]);
    await click(button("Delete bot"));
    expect(calls("delete_bot")).toEqual([{ projectId: "default", botId: "new-bot" }]);
    expect(host.textContent).toContain("No bots in this project yet.");
    expect(button("New bot")).toBeDefined();
  });

  it.each(["create_bot", "update_bot", "delete_bot"])("keeps the form open after a failed %s", async (command) => {
    bridge.answers[command] = () => {
      throw new Error("Operation failed");
    };
    await mount();
    await click(button("Bots"));
    if (command === "create_bot") {
      await click(button("New bot"));
      await fill(botForm().querySelector("input")!, "Draft bot");
    } else await click(card("worker"));
    if (command === "delete_bot") await click(button("Delete bot"));
    else await submitBot();
    expect(botForm().querySelector('[role="alert"]')?.textContent).toContain("Operation failed");
    expect(botForm().querySelector("input")?.value).toBe(command === "create_bot" ? "Draft bot" : "worker");
    await click(button("Cancel"));
    expect(card("worker")).toBeDefined();
  });

  it("shows only the current project's bots and ignores late navigation from another project's save", async () => {
    const saving = deferred<BotView>();
    bridge.answers.update_bot = () => saving.promise;
    await mount();
    await click(button("Bots"));
    await click(card("worker"));
    await submitBot();
    await project("second");
    expect(host.querySelector(".project-overview")).not.toBeNull();
    await click(button("Bots"));
    expect(cards().map((button) => button.querySelector("strong")?.textContent)).toEqual(["second-worker"]);
    await click(card("second-worker"));
    await interact(async () => saving.resolve({ ...bot("worker"), display_name: "Updated worker" }));
    expect(botForm().querySelector("input")?.value).toBe("second-worker");
    await project("default");
    await click(button("Bots"));
    expect(card("Updated worker")).toBeDefined();
    expect(card("second-worker")).toBeUndefined();
  });

  it("updates configuration and status on cards and excludes archived waiting sessions", async () => {
    const waiting: SessionView = {
      id: "waiting",
      project_id: "default",
      bot_id: "worker",
      number: 1,
      title: null,
      provider_session_id: null,
      session_config_version: null,
      opened_by: null,
      created_at: "t",
      last_activity_at: "t",
      archived_at: null,
      waiting_question_id: "q",
      waiting_options: [],
      waiting_since: "t",
      open_request_id: null,
      seen_at: null,
      status: "idle",
    };
    bridge.answers.list_sessions = () => [{ ...waiting, id: "archived", bot_id: "master", archived_at: "t" }];
    await mount();
    await click(button("Bots"));
    expect(card("worker").textContent).toContain("Claude Code");
    expect(card("worker").textContent).toContain("Default model");
    expect(card("master").textContent).not.toContain("Waiting for your answer");
    await emit({ type: "bot_status", bot_id: "worker", status: "working" });
    await emit({ type: "session_added", session: waiting });
    expect(card("worker").textContent).toContain("Working…");
    expect(card("worker").textContent).toContain("Waiting for your answer");
    await emit({ type: "bot_updated", bot: { ...bot("worker"), provider: "codex", model: "custom-model" } });
    expect(card("worker").textContent).toContain("Codex");
    expect(card("worker").textContent).toContain("custom-model");
    expect(card("worker").textContent).toContain("Working…");
    await emit({ type: "session_updated", session: { ...waiting, archived_at: "t" } });
    expect(card("worker").textContent).not.toContain("Waiting for your answer");
  });
});

describe("one task creation interface", () => {
  it("opens the project overview by default and prepares a delivery on the Feature route without starting it", async () => {
    bridge.answers.list_workflows = () =>
      ["Dev: Quick fix", "Dev: Feature", "Dev: Large feature"].map((name, i) => ({
        ...workflow,
        id: `route-${i}`,
        name,
      }));
    bridge.answers.get_delivery_settings = () => ({
      settings: {
        repository: "/code",
        base_branch: "main",
        separate_copies: true,
        workflows: [],
        test_command: "",
        test_environment: "",
        browser_qa: false,
        roles: { writer: "worker", reviewer: "master", qa: "master" },
      },
      problems: [],
      check: { status: "not_checked", checked_at: null, items: [], task_id: null },
      copies: 0,
    });
    await interact(async () => (dispose = mountView(host, () => <App />)));
    expect(host.querySelector(".project-overview")).not.toBeNull();
    await click(button("New single task"));
    expect(form().querySelector("select")?.value).toBe("workflow:route-1");
    expect(calls("create_work_item")).toEqual([]);
    expect(form().querySelector("textarea")?.value).toBe("");
  });

  it("opens the shared task form from the board and workflow Run", async () => {
    await mount();
    await click(button("New task"));
    expect(dialog().open).toBe(true);
    expect(host.querySelector("aside.drawer")).toBeNull();
    expect(document.activeElement).toBe(form().querySelector("textarea"));
    expect(form().textContent).toContain("Title (optional)");
    expect(form().querySelector("select")?.value).toBe("bot:master");
    await click(button("Close"));
    await click(button("Workflows"));
    await click(button("Workflow definitions"));
    await click(button("Run"));
    expect(dialog().open).toBe(true);
    expect(form().querySelector("select")?.value).toBe("workflow:flow");
    expect(host.querySelector(".workflow-start-map")).toBeNull();
    await fill(form().querySelector("textarea")!, "Review the change");
    await click(button("Create task"));
    expect(calls("create_work_item")).toEqual([
      {
        projectId: "default",
        input: {
          parent_id: null,
          title: "",
          instructions: "Review the change",
          executor: { kind: "workflow", name: "Review" },
          manual_start: false,
          depends_on: [],
          files: [],
        },
      },
    ]);
    expect(calls("send_message")).toEqual([]);
  });

  it("opens the task form on Dev: Feature from the installed Development pack's Start", async () => {
    const route = (id: string, name: string) => ({
      ...workflow,
      id,
      name,
      def: { ...workflow.def, version: 2, steps: [{ ...workflow.def.steps[0], bot_id: "", role: "writer" }] },
    });
    bridge.answers.list_workflows = () => [
      route("quick", "Dev: Quick fix"),
      route("feature", "Dev: Feature"),
      route("large", "Dev: Large feature"),
    ];
    bridge.answers.preview_builtin_pack = () => ({
      preview: {
        providers: [],
        can_add_new: true,
        can_replace: true,
        token: "t",
        skills: [],
        bots: [],
        workflows: [],
      },
      changes: [],
      retired: [],
      unused: [],
      old_tasks: [],
      workflow_id: "feature",
    });
    await interact(async () => (dispose = mountView(host, () => <App />)));
    await click(button("Workflows"));
    await click(button("Workflow definitions"));
    await click(button("Install Development Delivery"));
    await click(button("Start a development task"));
    expect(dialog().open).toBe(true);
    expect(form().querySelector("select")?.value).toBe("workflow:feature");
    expect(calls("create_work_item")).toEqual([]);
  });

  it("opens the same form for subtasks with sibling dependencies", async () => {
    items = [item("parent"), { ...item("sibling"), parent_id: "parent" }];
    await mount();
    await click(button("Show Pending (2)"));
    await click(button("Add subtask"));
    expect(dialog().open).toBe(true);
    expect(form().textContent).toContain("Parent: parent");
    expect(form().querySelector("fieldset")).toBeNull();
    await click(button("Depends on"));
    expect(form().querySelector("fieldset")?.textContent).toContain("sibling");
    await fill(form().querySelector("textarea")!, "Child instructions");
    await click(form().querySelector<HTMLInputElement>("fieldset input")!);
    await click(button("Create task"));
    expect(calls("create_work_item")[0]).toMatchObject({
      input: { parent_id: "parent", depends_on: ["sibling"] },
    });
  });

  it("keeps drafts and attachments through delayed loading, a failure, and retry", async () => {
    const read = deferred<WorkItem[]>();
    bridge.answers.list_work_items = () => read.promise;
    await mount();
    expect(host.textContent).toContain("Loading tasks");
    await click(button("New task"));
    await fill(form().querySelector("textarea")!, "Keep this draft");
    await click(button("Attach files"));
    await interact(async () =>
      bridge.drop?.({ payload: { type: "drop", paths: ["/tmp/report.txt", "/tmp/image.png"] } }),
    );
    expect(form().querySelectorAll(".chip")).toHaveLength(2);
    await interact(async () => read.reject(new Error("Task load failed")));
    expect(host.textContent).toContain("Could not load tasks.");
    expect(form().querySelector("textarea")?.value).toBe("Keep this draft");
    bridge.answers.list_work_items = () => [];
    await click(button("Retry"));
    expect(form().querySelectorAll(".chip")).toHaveLength(2);
    await click(button("Create task"));
    expect(calls("create_work_item")[0]).toMatchObject({
      input: { files: ["/tmp/report.txt", "/tmp/image.png"] },
    });
    expect(form()).toBeNull();
  });

  it("preserves loaded cards on refresh failure and allows creation while the first read is pending", async () => {
    items = [item("existing")];
    await mount();
    await click(button("Show Pending (1)"));
    bridge.answers.list_work_items = () => Promise.reject(new Error("Refresh failed"));
    await refresh();
    expect(host.querySelector(".task-title")?.textContent).toBe("existing");
    await click(button("New task"));
    await fill(form().querySelector("textarea")!, "Independent creation");
    await click(button("Create task"));
    expect(calls("create_work_item")).toHaveLength(1);
  });

  it("preserves form contents after a failed create and prevents duplicate submissions", async () => {
    const pending = deferred<WorkItem>();
    bridge.answers.create_work_item = () => pending.promise;
    await mount();
    await click(button("New task"));
    await fill(form().querySelector("textarea")!, "Do this");
    await click(button("Attach files"));
    const submit = button("Create task");
    await click(submit);
    await click(submit);
    expect(submit.disabled).toBe(true);
    expect(button("Close").disabled).toBe(true);
    await cancel();
    await key("Enter", { metaKey: true });
    expect(dialog().open).toBe(true);
    expect(bridge.ask).not.toHaveBeenCalled();
    expect(calls("create_work_item")).toHaveLength(1);
    await interact(async () => pending.reject(new Error("File unavailable")));
    expect(form().textContent).toContain("File unavailable");
    expect(form().querySelector("textarea")?.value).toBe("Do this");
    expect(form().querySelectorAll(".chip")).toHaveLength(1);
    await click(button("Remove report.txt"));
    expect(form().querySelectorAll(".chip")).toHaveLength(0);
  });

  it("closes an empty dialog and restores focus without asking", async () => {
    await mount();
    const trigger = button("New task");
    trigger.focus();
    await click(trigger);
    await cancel();
    expect(dialog()).toBeNull();
    expect(document.activeElement).toBe(trigger);
    expect(bridge.ask).not.toHaveBeenCalled();
  });

  it("ignores backdrop clicks and preserves a draft when discard is cancelled", async () => {
    await mount();
    await click(button("New task"));
    await fill(form().querySelector("textarea")!, "Keep my description");
    await click(button("Attach files"));
    await click(dialog());
    expect(dialog().open).toBe(true);
    expect(bridge.ask).not.toHaveBeenCalled();
    bridge.ask.mockResolvedValueOnce(false);
    await cancel();
    expect(form().querySelector("textarea")?.value).toBe("Keep my description");
    expect(form().querySelectorAll(".chip")).toHaveLength(1);
    expect(bridge.ask).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({ okLabel: "Discard draft", cancelLabel: "Keep editing" }),
    );
    await click(button("Close"));
    expect(dialog()).toBeNull();
    expect(calls("create_work_item")).toEqual([]);
  });

  it("collapses properties before Escape can discard changed start settings", async () => {
    await mount();
    await click(button("New task"));
    const trigger = button("Start automatically");
    await click(trigger);
    await click(form().querySelectorAll<HTMLInputElement>('input[type="radio"]')[1]);
    await key("Escape");
    expect(form().querySelector("fieldset")).toBeNull();
    expect(document.activeElement).toBe(trigger);
    expect(bridge.ask).not.toHaveBeenCalled();
    expect(trigger.textContent).toBe("Hold for manual start");
    bridge.ask.mockResolvedValueOnce(false);
    await cancel();
    expect(bridge.ask).toHaveBeenCalledOnce();
    expect(dialog().open).toBe(true);
  });

  it.each(["title", "attachment", "executor"])("confirms discarding a draft changed only by %s", async (changed) => {
    await mount();
    await click(button("New task"));
    if (changed === "title") await fill(form().querySelector("input")!, "Draft title");
    if (changed === "attachment") await click(button("Attach files"));
    if (changed === "executor")
      await interact(async () => {
        const select = form().querySelector("select")!;
        select.value = "bot:worker";
        select.dispatchEvent(new Event("change", { bubbles: true }));
      });
    await click(button("Close"));
    expect(bridge.ask).toHaveBeenCalledOnce();
    expect(dialog()).toBeNull();
  });

  it("does not submit, attach, or open another confirmation while discarding", async () => {
    const answer = deferred<boolean>();
    bridge.ask.mockReturnValue(answer.promise);
    await mount();
    await click(button("New task"));
    await fill(form().querySelector("textarea")!, "Draft");
    await cancel();
    await cancel();
    await key("Enter", { ctrlKey: true });
    await interact(async () => bridge.drop?.({ payload: { type: "drop", paths: ["/tmp/late.txt"] } }));
    expect(bridge.ask).toHaveBeenCalledOnce();
    expect(calls("create_work_item")).toEqual([]);
    expect(form().querySelectorAll(".chip")).toHaveLength(0);
    await interact(async () => answer.resolve(false));
    expect(button("Create task").disabled).toBe(false);
  });

  it.each(["metaKey", "ctrlKey"])(
    "submits valid descriptions with %s+Enter, while ordinary Enter stays in the editor",
    async (modifier) => {
      await mount();
      await click(button("New task"));
      await key("Enter", { [modifier]: true });
      expect(calls("create_work_item")).toEqual([]);
      await fill(form().querySelector("textarea")!, "Describe the work");
      await key("Enter");
      expect(calls("create_work_item")).toEqual([]);
      await key("Enter", { [modifier]: true });
      expect(calls("create_work_item")).toHaveLength(1);
      expect(dialog()).toBeNull();
    },
  );

  it("can retry workflow loading and prevents starting a workflow with a missing bot", async () => {
    bridge.answers.list_workflows = () => Promise.reject(new Error("Workflow load failed"));
    await mount();
    await click(button("New task"));
    expect(form().textContent).toContain("Workflow load failed");
    bridge.answers.list_workflows = () => [
      { ...workflow, def: { ...workflow.def, steps: [{ ...workflow.def.steps[0], bot_id: "missing" }] } },
    ];
    await click(button("Retry"));
    await interact(async () => {
      const select = form().querySelector("select")!;
      select.value = "workflow:flow";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await fill(form().querySelector("textarea")!, "Work");
    expect(button("Create task").disabled).toBe(true);
    expect(form().querySelector('[role="alert"]')).not.toBeNull();
  });

  it("does not let late reads or creates close a different project's form", async () => {
    const read = deferred<WorkItem[]>(),
      create = deferred<WorkItem>();
    bridge.answers.list_work_items = ({ projectId }) => (projectId === "default" ? read.promise : []);
    bridge.answers.create_work_item = () => create.promise;
    await mount();
    await click(button("New task"));
    await fill(form().querySelector("textarea")!, "First project");
    await click(button("Create task"));
    await project("second");
    expect(form()).toBeNull();
    await click(button("Task board"));
    await click(button("New task"));
    await fill(form().querySelector("textarea")!, "Second project");
    await interact(async () => {
      read.resolve([item("old")]);
      create.resolve(item("late"));
    });
    expect(form().querySelector("textarea")?.value).toBe("Second project");
    expect(host.querySelectorAll(".task-title")).toHaveLength(0);
  });
});

describe("project workflow hub", () => {
  const snapshot = { runs: [], plans: [], reviews: [], specs: [] };
  const blank = { features: [], milestones: [], deliveries: [] };
  const open = async () => {
    await interact(async () => (dispose = mountView(host, () => <App />)));
  };
  const current = () => host.querySelector(".hub-nav [aria-current=page]")?.textContent;
  const search = () => host.querySelector<HTMLInputElement>('.workflow-hub input[type="search"]')!;
  beforeEach(() => {
    bridge.answers.project_hub = () => snapshot;
    bridge.answers.project_roadmap = () => blank;
    bridge.answers.workflow_history = () => [];
    bridge.answers.list_lessons = () => [];
  });

  it("uses the same dashboard for both entry points and retains filters across all pages", async () => {
    await open();
    expect(current()).toBe("Dashboard");
    await click(button("Workflow runs"));
    await fill(search(), "retired custom route");
    expect(calls("workflow_history").pop()).toMatchObject({
      projectId: "default",
      filter: { search: "retired custom route" },
    });
    for (const page of [
      "Specifications",
      "Execution plans",
      "Reviews & QA",
      "Lessons learned",
      "Roadmap",
      "Workflow definitions",
    ]) {
      await click(button(page));
      expect(current()).toBe(page);
    }
    await click(button("Workflow runs"));
    expect(search().value).toBe("retired custom route");
    await click(button("Workflows"));
    expect(current()).toBe("Dashboard");
    await click(button("Roadmap"));
    await click(button("Overview"));
    expect(current()).toBe("Dashboard");
    await project("second");
    await click(button("Workflow runs"));
    expect(search().value).toBe("");
    expect(calls("workflow_history").pop()).toMatchObject({ projectId: "second" });
  });

  it("keeps a dashboard reply during refresh and clears it for a new question", async () => {
    const waiting: SessionView = {
      id: "waiting",
      project_id: "default",
      bot_id: "worker",
      number: 1,
      title: null,
      provider_session_id: null,
      session_config_version: null,
      opened_by: null,
      created_at: "t",
      last_activity_at: "t",
      archived_at: null,
      waiting_question_id: "q",
      waiting_options: [],
      waiting_since: "t",
      open_request_id: null,
      seen_at: null,
      status: "idle",
    };
    bridge.answers.list_sessions = () => [waiting];
    bridge.answers.session_activity = () => [{ session_id: waiting.id, question: "Continue?" }];
    await open();
    const box = () => host.querySelector<HTMLTextAreaElement>(".hub-attention textarea")!;
    box().closest("details")!.open = true;
    await fill(box(), "In progress");
    box().focus();
    vi.useFakeTimers();
    try {
      await refresh();
      await interact(async () => {
        await vi.advanceTimersByTimeAsync(300);
      });
      expect(box().value).toBe("In progress");
      expect(document.activeElement).toBe(box());
      await emit({ type: "session_updated", session: { ...waiting, waiting_question_id: "next" } });
      expect(box().value).toBe("");
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps a focused roadmap draft through an incoming work item refresh", async () => {
    await open();
    await click(button("New feature"));
    const title = host.querySelector<HTMLInputElement>('input[name="title"]')!;
    await fill(title, "In progress");
    title.focus();
    vi.useFakeTimers();
    try {
      const reads = calls("project_roadmap").length;
      await refresh();
      await interact(async () => {
        await vi.advanceTimersByTimeAsync(300);
      });
      expect(calls("project_roadmap")).toHaveLength(reads + 1);
      expect(document.activeElement).toBe(title);
      expect(title.value).toBe("In progress");
    } finally {
      vi.useRealTimers();
    }
  });

  it("plans a future feature independently and offers an explicit linked workflow form", async () => {
    let roadmap = blank as { features: unknown[]; milestones: never[]; deliveries: never[] };
    bridge.answers.project_roadmap = () => roadmap;
    bridge.answers.change_roadmap = ({ change }) => {
      roadmap = { ...blank, features: [{ ...change, id: "future", updated_at: "2026-12-01" }] };
      return "future";
    };
    await open();
    await click(button("New feature"));
    await fill(host.querySelector('input[name="title"]')!, "Import notes");
    host.querySelector<HTMLSelectElement>('select[name="priority"]')!.value = "1";
    await click(button("Save"));
    expect(calls("change_roadmap")).toMatchObject([
      { projectId: "default", change: { title: "Import notes", priority: 1, position: "next" } },
    ]);
    expect(calls("create_work_item")).toEqual([]);
    expect(calls("start_work_item")).toEqual([]);
    await click(button("Run workflow"));
    expect(form().querySelector("textarea")?.value).toBe("Import notes");
    expect(calls("create_work_item")).toEqual([]);
    await interact(async () => {
      form().dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
    expect(calls("create_work_item")).toMatchObject([
      {
        projectId: "default",
        feature: "future",
        input: { parent_id: null, executor: { kind: "workflow", name: "Review" }, instructions: "Import notes" },
      },
    ]);
    await click(button("Run workflow"));
    expect(dialog().open).toBe(true);
    await project("second");
    expect(dialog()).toBeNull();
  });

  it("recovers a failed hub read and coalesces current-project updates", async () => {
    bridge.answers.project_hub = () => {
      throw Error("Read failed");
    };
    await open();
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("Read failed");
    bridge.answers.project_hub = () => snapshot;
    await click(button("Retry"));
    expect(host.querySelector('[role="alert"]')).toBeNull();
    vi.useFakeTimers();
    try {
      const reads = calls("project_hub").length;
      await emit({ type: "work_items_changed", project_id: "second" });
      await interact(async () => {
        await vi.advanceTimersByTimeAsync(300);
      });
      expect(calls("project_hub")).toHaveLength(reads);
      await refresh();
      await refresh();
      await interact(async () => {
        await vi.advanceTimersByTimeAsync(300);
      });
      expect(calls("project_hub")).toHaveLength(reads + 1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("requires a fresh, separate action to start work on an approved plan", async () => {
    let approved = false;
    const plan = { id: "plan", title: "CSV", controlled: true, date: "2026-12-01", done: 0, total: 1 };
    bridge.answers.project_hub = () => ({
      ...snapshot,
      plans: [{ ...plan, status: approved ? "approved" : "proposed" }],
    });
    bridge.answers.plan_detail = () => ({
      ...plan,
      status: "active",
      revision: approved ? 8 : 7,
      control: { approved },
      tasks: [
        {
          spec: { key: "first", title: "Button", acceptance_criteria: ["CSV:R1"], depends_on: [] },
          state: "waiting",
        },
      ],
    });
    bridge.answers.control_parts = ({ action }) => {
      approved = action.kind === "approve_plan";
    };
    await open();
    await click(button("Execution plans"));
    expect(calls("plan_detail")).toHaveLength(0);
    await click(host.querySelector<HTMLButtonElement>(".hub-index button")!);
    expect(host.textContent).not.toContain("Work on all tasks");
    await click(button("Approve task plan"));
    expect(calls("control_parts")).toEqual([
      { projectId: "default", runId: "plan", revision: 7, action: { kind: "approve_plan" } },
    ]);
    await click(button("Work on all tasks"));
    expect(calls("control_parts").pop()).toEqual({
      projectId: "default",
      runId: "plan",
      revision: 8,
      action: { kind: "start", mode: "all" },
    });
  });

  it("keeps historical blockers in Reviews after the run ends", async () => {
    const run = { id: "r", name: "Export", status: "finished", started: "2026-12-01", ended: "2026-12-02" };
    const review = {
      run: "r",
      step: "plan",
      title: "Old blocker",
      date: "2026-12-01",
      severity: [],
      checks: [],
      status: "blocked",
    };
    bridge.answers.project_hub = () => ({ ...snapshot, runs: [run], reviews: [review] });
    await open();
    expect(host.querySelector(".hub-attention")?.textContent ?? "").not.toContain("Old blocker");
    await click(button("Reviews & QA"));
    expect(host.querySelector(".hub-index")?.textContent).toContain("Old blocker");
  });

  it("drills into skipped and failed checks without counting the parent verdict twice", async () => {
    const row = {
      run: "run",
      bot: "worker",
      date: "2026-12-01",
      severity: [],
      stage: "review_change",
      status: "passed",
    };
    bridge.answers.project_hub = () => ({
      ...snapshot,
      reviews: [
        { ...row, step: "qa", title: "Browser", checks: [{ name: "Sign in", status: "skipped" }] },
        { ...row, step: "tests", title: "Unit tests", checks: [{ name: "Baseline", status: "failed_before" }] },
      ],
    });
    await open();
    await click(button("Reviews & QA"));
    expect(button("0Passed")).toBeDefined();
    await click(button("1Skipped"));
    expect(host.querySelector(".hub-index")?.textContent).toContain("Browser");
    expect(host.querySelector(".hub-index")?.textContent).not.toContain("Unit tests");
    await click(button("1Failed"));
    expect(host.querySelector(".hub-index")?.textContent).toContain("Baseline");
    expect(host.querySelector(".hub-index")?.textContent).not.toContain("Browser");
  });
});
