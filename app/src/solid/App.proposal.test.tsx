import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BotView, Message, NewWorkItem, SessionView, UiEvent, WorkItem, Workflow } from "../api";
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
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: async () => true, open: async () => null }));
vi.mock("./TerminalView", () => ({ default: () => <div /> }));

const NOW = new Date().toISOString();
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
  created_at: NOW,
  updated_at: NOW,
  status: "offline",
});
const chat: SessionView = {
  project_id: "default",
  id: "chat",
  bot_id: "master",
  number: 1,
  title: "Notes export",
  provider_session_id: null,
  session_config_version: null,
  opened_by: null,
  created_at: NOW,
  last_activity_at: NOW,
  archived_at: null,
  waiting_question_id: null,
  waiting_options: [],
  waiting_since: null,
  open_request_id: null,
  seen_at: null,
  status: "offline",
};
const task: WorkItem = {
  id: "chat",
  project_id: "default",
  parent_id: null,
  title: "Notes export",
  instructions: "Export notes",
  state: "finished",
  outcome: "succeeded",
  primary_session_id: "chat",
  session_ids: ["chat"],
  workflow_run_id: null,
  orchestration_id: null,
  execution: null,
  manual_start: false,
  created_at: NOW,
  finished_at: NOW,
  archived_at: null,
  result_message_id: null,
  depends_on: [],
  review_depth: "one",
};
const route = (id: string, name: string): Workflow => ({
  project_id: "default",
  id,
  name,
  when_to_use: "",
  created_at: NOW,
  updated_at: NOW,
  def: {
    version: 2,
    start: "write",
    start_pos: null,
    done_pos: null,
    steps: [
      {
        id: "write",
        name: "Write",
        bot_id: "",
        role: "writer",
        instructions: "Write it.",
        arrows: [{ to: "done", outcome: null }],
        pos: null,
      },
    ],
  },
});
const card = (workflow: string, review?: string): Message => ({
  id: "card",
  thread_id: "t",
  sender: "master",
  recipient: "user",
  sender_session: "chat",
  recipient_session: null,
  kind: "system",
  body: "",
  attachments: [{ name: "mockup.png", path: "/data/result-evidence/01/mockup.png", sha256: "abc" }],
  system_code: "delivery_proposal",
  system_params: {
    title: "Export notes as CSV",
    workflow,
    why: "It adds a screen, so the spec is worth agreeing first.",
    request: "Let people export their notes as CSV.",
    proposed_by: "master",
    ...(review ? { review } : {}),
  },
  status: "delivered",
  chain_id: "c",
  hop: 1,
  in_reply_to: null,
  created_at: NOW,
  delivered_at: NOW,
  task_id: null,
  task_name: null,
  task_since: null,
  workflow_mark: null,
  workflow_request: false,
});

let dispose: () => void, host: HTMLElement, suggested: string;
const called = (command: string) => tauri.calls.filter(([name]) => name === command).map(([, args]) => args);
const form = () => host.querySelector<HTMLFormElement>(".work-form");
function button(label: string, scope: Element = host): HTMLButtonElement {
  const found = [...scope.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === label || b.getAttribute("aria-label") === label,
  );
  expect(found, `button ${label}`).toBeDefined();
  return found!;
}
const click = (element: HTMLElement) => interact(async () => element.click());
async function openSuggestion() {
  await click(button("Notes export", host.querySelector('[data-column="finished"]')!));
  await click(button("Review and create", host.querySelector(".proposal-card")!));
}

beforeEach(() => {
  globalThis.localStorage?.clear();
  tauri.calls = [];
  tauri.listeners.clear();
  suggested = "Dev: Feature";
  tauri.answers = {
    list_projects: () => [
      { id: "default", name: "Default", default_directory: null, default_provider: "claude", archived_at: null },
    ],
    get_settings: () => ({ setup_done: true, language_resolved: "en" }),
    list_bots: () => [bot("master"), bot("writer")],
    project_overview: () => ({ deliveries: [], earlier: [], needs_you: [], waiting: [] }),
    list_work_items: () => [task],
    list_sessions: () => [chat],
    list_bot_threads: () => [],
    get_paused: () => false,
    usage_limits: () => [],
    detect_providers: () => [],
    list_skills: () => [],
    list_tasks: () => [],
    session_activity: () => [],
    session_glances: () => [],
    list_workflows: () => [route("feature", "Dev: Feature"), route("quick", "Dev: Quick fix")],
    get_delivery_settings: () => ({
      settings: {
        repository: "/code",
        base_branch: "main",
        separate_copies: true,
        workflows: [],
        test_command: "",
        test_environment: "",
        browser_qa: false,
        roles: { writer: "writer", reviewer: null, qa: null },
      },
      problems: [],
      check: { status: "not_checked", checked_at: null, items: [], task_id: null },
      copies: 0,
    }),
    get_session_messages: () => [card(suggested)],
    create_work_item: (args) => ({ ...task, id: "created", title: (args as { input: NewWorkItem }).input.title ?? "" }),
  };
  host = document.createElement("div");
  document.body.append(host);
});
afterEach(async () => {
  await interact(async () => dispose());
  host.remove();
});

describe("a task a bot suggested in a chat", () => {
  it("shows the review the bot suggested in the task form, and leaves one reviewer chosen", async () => {
    const quick = route("quick", "Dev: Quick fix");
    quick.def.steps = [
      {
        id: "write",
        name: "Write",
        bot_id: "",
        role: "writer",
        instructions: "Write it.",
        arrows: [{ to: "review", outcome: null }],
        pos: null,
      },
      {
        id: "review",
        name: "Review",
        bot_id: "",
        role: "reviewer",
        instructions: "Review it.",
        pos: null,
        review: { maker: "write", max_rounds: 3, scaled: true },
        arrows: [
          { to: "done", outcome: "passed" },
          { to: "write", outcome: "changes_needed" },
        ],
      },
    ];
    tauri.answers.list_workflows = () => [quick];
    tauri.answers.get_delivery_settings = () => ({
      settings: {
        repository: "/code",
        base_branch: "main",
        separate_copies: true,
        workflows: [],
        test_command: "npm test",
        test_environment: "",
        browser_qa: false,
        allow_no_review: true,
        roles: { writer: "writer", reviewer: "master", qa: null },
      },
      problems: [],
      check: { status: "not_checked", checked_at: null, items: [], task_id: null },
      copies: 0,
    });
    tauri.answers.get_session_messages = () => [card("Dev: Quick fix", "none")];
    await interact(async () => (dispose = mountView(host, () => <App />)));
    await click(button("Task board"));
    await openSuggestion();
    expect(form()!.textContent).toContain("@master suggests: No review");
    await click(button("Create task"));
    expect(called("create_work_item")).toEqual([
      { projectId: "default", input: expect.not.objectContaining({ review_depth: "none" }) },
    ]);
  });

  it("opens the task form filled in, and creates the task only as the user leaves it when they press Create", async () => {
    await interact(async () => (dispose = mountView(host, () => <App />)));
    await click(button("Task board"));
    await openSuggestion();
    expect(host.querySelector(".drawer")).toBeNull();
    expect(form()!.querySelector<HTMLInputElement>("input.editor-title")!.value).toBe("Export notes as CSV");
    expect(form()!.querySelector("textarea")!.value).toBe("Let people export their notes as CSV.");
    expect(form()!.querySelector(".task-files")?.textContent).toContain("mockup.png");
    expect(form()!.querySelector("select")!.value).toBe("workflow:feature");
    expect(form()!.textContent).toContain("Drafted by @master. Check it before you create the task.");
    expect(form()!.textContent).toContain("Suggested: Dev: Feature");
    expect(called("create_work_item")).toEqual([]);
    await interact(async () => {
      const select = form()!.querySelector("select")!;
      select.value = "workflow:quick";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await click(button("Create task"));
    expect(called("create_work_item")).toEqual([
      {
        projectId: "default",
        input: {
          parent_id: null,
          title: "Export notes as CSV",
          instructions: "Let people export their notes as CSV.",
          manual_start: false,
          depends_on: [],
          files: ["/data/result-evidence/01/mockup.png"],
          executor: { kind: "workflow", name: "Dev: Quick fix" },
        },
      },
    ]);
    expect(called("send_message")).toEqual([]);
  });

  it("keeps the card after the task is created, and opens a new filled-in form from it", async () => {
    await interact(async () => (dispose = mountView(host, () => <App />)));
    await click(button("Task board"));
    await openSuggestion();
    await click(button("Create task"));
    await openSuggestion();
    expect(form()!.querySelector<HTMLInputElement>("input.editor-title")!.value).toBe("Export notes as CSV");
    expect(form()!.querySelector("select")!.value).toBe("workflow:feature");
    expect(called("create_work_item")).toHaveLength(1);
  });

  it("selects no workflow when the suggested one is no longer in the project", async () => {
    suggested = "Dev: Gone";
    await interact(async () => (dispose = mountView(host, () => <App />)));
    await click(button("Task board"));
    await openSuggestion();
    expect(form()!.querySelector("select")!.value).toBe("");
    expect(form()!.textContent).toContain("Suggested: Dev: Gone");
    expect(button("Create task").disabled).toBe(true);
  });
});
