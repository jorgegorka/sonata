import { onSettled } from "solid-js";
import { createSignal } from "solid-js";
import { useProject } from "./context";
import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type {
  BotView,
  Orchestration,
  OrchestrationTask,
  RunGlance,
  SessionActivity,
  SessionView,
  WorkItem,
} from "../api";
import { taskExecution, taskProgress } from "../workItems";
import i18n from "./i18n";
import { WorkBoard } from "./Board";
import type { TaskCreation } from "./WorkItemForm";
const calls = vi.hoisted(() => [] as [string, unknown][]);
const answers = vi.hoisted(() => ({}) as Record<string, unknown>);
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (name: string, args: unknown) => {
    calls.push([name, args]);
    return Promise.resolve(name in answers ? answers[name] : []);
  },
}));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
const bot: BotView = {
  id: "b",
  project_id: "default",
  handle: "worker",
  display_name: "Worker",
  color: "#456789",
  provider: "claude",
  model: null,
  instructions: "",
  config_version: 1,
  skill_ids: [],
  created_at: "t",
  updated_at: "t",
  status: "idle",
};
const session = (id: string): SessionView => ({
  id,
  project_id: "default",
  bot_id: "b",
  number: 1,
  title: id,
  provider_session_id: null,
  session_config_version: null,
  opened_by: null,
  created_at: "2026-11-27T10:00:00Z",
  last_activity_at: "2026-11-27T10:00:00Z",
  archived_at: null,
  waiting_question_id: null,
  waiting_options: [],
  waiting_since: null,
  open_request_id: null,
  seen_at: null,
  status: "idle",
});
const item = (id: string, extra: Partial<WorkItem> = {}): WorkItem => ({
  id,
  project_id: "default",
  parent_id: null,
  title: id,
  instructions: "Do the work",
  state: "working",
  outcome: null,
  primary_session_id: id,
  session_ids: [id],
  workflow_run_id: null,
  orchestration_id: null,
  execution: null,
  manual_start: false,
  created_at: "2026-11-27T10:00:00Z",
  finished_at: null,
  archived_at: null,
  result_message_id: null,
  depends_on: [],
  review_depth: "one",
  ...extra,
});
const data = { activity: {}, glances: {}, attentionSince: {} };
let dispose: (() => void) | undefined, host: HTMLDivElement;
beforeAll(() => i18n.changeLanguage("en"));
afterEach(async () => {
  if (dispose) await interact(async () => dispose!());
  dispose = undefined;
  host?.remove();
  calls.length = 0;
  for (const name in answers) delete answers[name];
});
function BoardWithCreation({ items, board = data }: { items: WorkItem[]; board?: typeof data }) {
  const [creation, setCreation] = createSignal<TaskCreation | null>(null);
  const project = useProject();
  onSettled(() => {
    project.bots.replace([bot]);
    project.sessions.replace(items.flatMap((w) => w.session_ids.map(session)));
    project.items.replace(items);
  });
  return (
    <WorkBoard
      onBack={() => {}}
      onBrowser={() => {}}
      onEdit={() => {}}
      paused={false}
      limits={[]}
      onOpen={() => {}}
      creation={creation()}
      onCreate={(parent) => setCreation({ id: 1, parent })}
      onCloseCreation={() => setCreation(null)}
      onError={(e) => {
        throw e;
      }}
      data={board}
      now={new Date("2026-11-27T11:00:00Z")}
    />
  );
}
async function mount(items: WorkItem[], activity: Record<string, SessionActivity> = {}) {
  host = document.createElement("div");
  document.body.append(host);
  const board = { ...data, activity };
  answers.create_work_item = item("new");
  await interact(async () => (dispose = mountView(host, () => <BoardWithCreation items={items} board={board} />)));
}
const button = (text: string) => [...host.querySelectorAll("button")].find((b) => b.textContent === text)!;
async function fill(field: HTMLInputElement | HTMLTextAreaElement, value: string) {
  await interact(async () => {
    const prototype = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(prototype, "value")!.set!.call(field, value);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
describe("unified tasks", () => {
  it.each([
    { title: "", parent: false },
    { title: " \t ", parent: true },
    { title: "Custom title", parent: false },
  ])("creates work with title '$title' and parent $parent", async ({ title, parent }) => {
    await mount(parent ? [item("parent")] : []);
    await interact(async () => button(parent ? "Add subtask" : "New task").click());
    const form = host.querySelector("form")!;
    const instructions = "Review the login flow\nCheck the password reset too.";
    expect(form.textContent).toContain("Title (optional)");
    expect(form.textContent).toContain("Leave blank to use the beginning of the description.");
    await fill(form.querySelector("input")!, title);
    await fill(form.querySelector("textarea")!, instructions);
    await interact(async () => button("Start automatically").click());
    await interact(async () => form.querySelectorAll<HTMLInputElement>('input[type="radio"]')[1].click());
    expect(form.checkValidity()).toBe(true);
    expect(button("Create task").disabled).toBe(false);
    await interact(async () => button("Create task").click());
    expect(calls).toContainEqual([
      "create_work_item",
      {
        input: {
          parent_id: parent ? "parent" : null,
          title,
          instructions,
          manual_start: true,
          depends_on: [],
          files: [],
          executor: { kind: "bot", handle: "worker" },
        },
      },
    ]);
    expect(host.querySelector("form")).toBeNull();
  });
  it("requires a nonblank description even when a title is supplied", async () => {
    await mount([]);
    await interact(async () => button("New task").click());
    const form = host.querySelector("form")!;
    const instructions = form.querySelector("textarea")!;
    await fill(form.querySelector("input")!, "Custom title");
    expect(instructions.required).toBe(true);
    expect(form.checkValidity()).toBe(false);
    expect(button("Create task").disabled).toBe(true);
    await fill(instructions, " \n\t ");
    expect(button("Create task").disabled).toBe(true);
    await interact(async () => form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
    expect(calls.some(([name]) => name === "create_work_item")).toBe(false);
    await fill(instructions, "Describe the work");
    expect(button("Create task").disabled).toBe(false);
  });
  it("does not finish an idle conversation without an explicit result", () => {
    const execution = taskExecution(item("parent"), {
      sessions: [session("parent")],
      ...data,
      paused: false,
      limits: [],
      providers: { b: "claude" },
    });
    expect(execution?.column).toBe("running");
  });
  const glance = (status: RunGlance["status"]) => ({ status, holder: null }) as RunGlance;
  const activityOf = (id: string, workflow: RunGlance | null): SessionActivity => ({
    session_id: id,
    working_on: null,
    queued: 0,
    question: null,
    last_sent: null,
    cut_off: null,
    last_reply: null,
    last_for_user_at: null,
    run_of: null,
    workflow,
  });
  it.each([
    {
      what: "a helper still works",
      helper: { status: "working" } as Partial<SessionView>,
      run: null,
      column: "running",
    },
    {
      what: "a helper asks the user",
      helper: { waiting_question_id: "q", waiting_since: "2026-11-27T10:30:00Z" },
      run: null,
      column: "needs_you",
    },
    { what: "its workflow waits for the user", helper: {}, run: "paused", column: "needs_you" },
    { what: "its workflow still runs", helper: {}, run: "running", column: "running" },
    { what: "everything is quiet", helper: {}, run: "finished", column: "finished" },
  ] as const)("puts a finished task in $column while $what", ({ helper, run, column }) => {
    const sessions = [session("parent"), { ...session("helper"), opened_by: "parent", ...helper }];
    const activity: Record<string, SessionActivity> = run === null ? {} : { parent: activityOf("parent", glance(run)) };
    const finished = item("parent", {
      state: "finished",
      outcome: "succeeded",
      session_ids: ["parent", "helper"],
      finished_at: "2026-11-27T10:20:00Z",
    });
    const execution = taskExecution(finished, {
      sessions,
      ...data,
      activity,
      paused: false,
      limits: [],
      providers: { b: "claude" },
    });
    expect(execution?.column).toBe(column);
  });
  const cutOff = (id: string): SessionActivity => ({
    ...activityOf(id, null),
    cut_off: { message_id: `m-${id}`, sender: "user", at: "2026-11-27T10:10:00Z" },
  });
  it.each([
    { outcome: "cancelled", column: "finished" },
    { outcome: "failed", column: "needs_you" },
    { outcome: "succeeded", column: "needs_you" },
  ] as const)("puts a $outcome task whose bot was cut off in $column", ({ outcome, column }) => {
    // Retry sends a cut-off turn again unless its task was cancelled; cancelling is what cut it off.
    const finished = item("parent", { state: "finished", outcome, finished_at: "2026-11-27T10:20:00Z" });
    const execution = taskExecution(finished, {
      sessions: [session("parent")],
      ...data,
      activity: { parent: cutOff("parent") },
      paused: false,
      limits: [],
      providers: { b: "claude" },
    });
    expect(execution?.column).toBe(column);
  });
  it("shows a cancelled task whose bot was cut off in Finished with Mark done and no Retry", async () => {
    await mount([item("parent", { state: "finished", outcome: "cancelled", finished_at: "2026-11-27T10:20:00Z" })], {
      parent: cutOff("parent"),
    });
    expect(host.querySelector('[data-column="needs_you"] article')).toBeNull();
    expect(host.querySelector('[data-column="finished"] article')?.textContent).toContain("Cancelled");
    expect([...host.querySelectorAll("button")].some((b) => b.textContent === "Retry")).toBe(false);
    await interact(async () => button("Mark done").click());
    expect(calls).toContainEqual(["archive_work_item", { taskId: "parent", archived: true }]);
  });
  it("counts only direct children, including Done, and distinguishes unsuccessful outcomes", () => {
    const items = [
      item("parent"),
      item("a", { parent_id: "parent", state: "finished" }),
      item("b", { parent_id: "parent", state: "done", outcome: "failed" }),
      item("grandchild", { parent_id: "a", state: "finished" }),
    ];
    expect(taskProgress("parent", items)).toEqual({ total: 2, finished: 2, unsuccessful: 1 });
  });
  it("hides Pending by default but keeps its count and parent progress visible", async () => {
    await mount([
      item("parent"),
      item("child", {
        parent_id: "parent",
        state: "pending",
        primary_session_id: null,
        session_ids: [],
        manual_start: true,
      }),
    ]);
    expect(host.querySelector('[data-column="pending"]')).toBeNull();
    expect(button("Show Pending (1)")).toBeTruthy();
    expect(host.querySelector("progress")?.max).toBe(1);
    expect(host.querySelector("progress")?.value).toBe(0);
    await interact(async () => button("Show Pending (1)").click());
    expect(host.querySelector('[data-column="pending"]')?.textContent).toContain("Held for manual start");
    await interact(async () => button("Start").click());
    expect(calls).toContainEqual(["start_work_item", { taskId: "child" }]);
  });
  it("says a part held back by another part of its delivery waits for its turn", async () => {
    const part = (id: string, extra: Partial<WorkItem>) =>
      item(id, {
        parent_id: "delivery",
        state: "pending",
        primary_session_id: null,
        session_ids: [],
        orchestration_id: "plan",
        ...extra,
      });
    await mount([item("delivery"), part("held", { waiting_turn: true }), part("queued", {})]);
    await interact(async () => button("Show Pending (2)").click());
    const cards = [...host.querySelectorAll('[data-column="pending"] article')].map((card) => card.textContent ?? "");
    expect(cards.find((text) => text.startsWith("held"))).toContain(
      "Waits for its turn: parts of one delivery run one at a time because they share one copy of the code.",
    );
    expect(cards.find((text) => text.startsWith("queued"))).toContain("Ready · queued for execution");
    expect(cards.find((text) => text.startsWith("queued"))).not.toContain("Waits for its turn");
  });
  it("says a delivery that waits for its turn on the project's branch waits for the line, and a held one for the PM", async () => {
    await mount([
      item("waiting", {
        state: "pending",
        primary_session_id: null,
        session_ids: [],
        workflow_run_id: "r-waiting",
        waiting_turn: true,
      }),
      item("held", { state: "finished", outcome: "cancelled", finished_at: "2026-11-27T10:30:00Z", turn_held: true }),
    ]);
    await interact(async () => button("Show Pending (1)").click());
    const waiting = host.querySelector('[data-column="pending"] article')?.textContent ?? "";
    expect(waiting).toContain("Waits for its turn: deliveries of this project add to one branch, one at a time.");
    expect(waiting).not.toContain("parts of one delivery");
    expect(host.querySelector('[data-column="finished"] article')?.textContent).toContain(
      "Stopped after changing the code. Keep or discard its changes on the Overview; later deliveries wait until you do.",
    );
  });
  it("renders parents and children as separate cards with the same status behavior", async () => {
    await mount([
      item("parent"),
      item("child", { parent_id: "parent", state: "finished", finished_at: "2026-11-27T10:30:00Z" }),
    ]);
    expect(host.querySelectorAll('[data-column="running"] article')).toHaveLength(1);
    expect(host.querySelectorAll('[data-column="finished"] article')).toHaveLength(1);
    expect(button("Parent: parent")).toBeTruthy();
    await interact(async () => button("Mark done").click());
    expect(calls).toContainEqual(["archive_work_item", { taskId: "child", archived: true }]);
  });
});

it("loads result receipts from the detailed card drawer without a live session", async () => {
  await mount([
    item("Finished batch", {
      state: "finished",
      primary_session_id: null,
      session_ids: [],
      result_message_id: "aggregate",
    }),
  ]);
  await interact(async () => button("Finished batch").click());
  expect(host.querySelector("aside")?.textContent).toContain("No structured receipt attached");
  expect(calls).toContainEqual(["receipt_records", { messageId: "aggregate" }]);
});

describe("a delivery whose task plan the PM controls", () => {
  const task = (key: string, state: OrchestrationTask["state"]): OrchestrationTask => ({
    spec: {
      key,
      title: key,
      instructions: `Build ${key}`,
      acceptance_criteria: [`spec:${key}`],
      executor: { kind: "workflow", name: "Dev: Quick fix" },
      depends_on: [],
      files: [],
    },
    state,
    session_id: null,
    workflow_run_id: null,
    request_message_id: null,
    result_message_id: state === "awaiting_review" ? "result-1" : null,
    result: state === "awaiting_review" ? "Implemented and reviewed." : null,
    attachments: [],
    review: null,
    archived_at: null,
  });
  const plan = (first: OrchestrationTask["state"], mode: "one" | "all"): Orchestration => ({
    id: "plan",
    project_id: "default",
    session_id: "planner",
    request_message_id: "request",
    title: "Export",
    goal: "Export notes",
    revision: 3,
    status: "active",
    control: { approved: true, materialized: true, legacy: false, mode, released_task: null },
    tasks: [task("Export button", first), task("Export rows", "waiting")],
    executions: [],
    approvable_tasks: first === "awaiting_review" ? ["Export button"] : [],
    final_message_id: null,
    final_report: null,
    final_files: [],
    created_at: "now",
    ended_at: null,
  });
  const cards = (run: Orchestration, delivery: WorkItem["state"]) => [
    item("Delivery", { state: delivery, primary_session_id: null, session_ids: ["planner"], workflow_run_id: "r1" }),
    ...run.tasks.map((part) =>
      item(part.spec.key, {
        parent_id: "Delivery",
        state: part.state === "waiting" ? "pending" : part.state === "awaiting_review" ? "needs_you" : "working",
        primary_session_id: null,
        session_ids: [],
        orchestration_id: "plan",
        execution: part,
      }),
    ),
  ];
  async function mountPlan(run: Orchestration, delivery: WorkItem["state"]) {
    answers.list_orchestrations = [run];
    await mount(cards(run, delivery));
    await interact(async () => {});
    expect(calls.some(([name]) => name === "list_orchestrations")).toBe(true);
  }
  const titled = (title: string) =>
    [...host.querySelectorAll<HTMLButtonElement>("button.task-title")].find((b) => b.textContent === title)!;

  it("keeps the plan and its controls off the compact cards and shows them on the delivery's detailed card", async () => {
    await mountPlan(plan("running", "all"), "working");
    await interact(async () => button("Show Pending (1)").click());
    expect(host.querySelectorAll("article")).toHaveLength(3);
    expect(host.querySelector(".parts-controls")).toBeNull();
    await interact(async () => titled("Delivery").click());
    const panel = host.querySelector("aside .parts-controls");
    expect(panel?.textContent).toContain("Task plan");
    expect(panel?.textContent).toContain("Build Export rows");
    expect(button("Pause after this task")).toBeTruthy();
    await interact(async () => titled("Export button").click());
    expect(host.querySelector("aside")?.getAttribute("aria-label")).toBe("Export button");
    expect(host.querySelector("aside .parts-controls")).toBeNull();
  });

  it("says on the compact cards that a part's result waits for the PM, and offers its review on the part's detailed card", async () => {
    await mountPlan(plan("awaiting_review", "one"), "needs_you");
    expect(host.querySelector(".parts-controls")).toBeNull();
    const needsYou = host.querySelector('[data-column="needs_you"]')!;
    expect(
      [...needsYou.querySelectorAll("article")].map((card) => card.querySelector(".task-title")?.textContent),
    ).toEqual(["Delivery", "Export button"]);
    expect(needsYou.textContent).toContain("Awaiting your review");
    await interact(async () => titled("Export button").click());
    expect(host.querySelector("aside .parts-controls")?.textContent).toContain("Ready for your review: Export button");
    await interact(async () => button("Approve task").click());
    expect(calls).toContainEqual([
      "control_parts",
      {
        runId: "plan",
        revision: 3,
        action: { kind: "approve_task", task: "Export button", result_message_id: "result-1" },
      },
    ]);
  });
});

describe("a finished delivery's task", () => {
  const delivery = () =>
    item("Delivery", {
      state: "finished",
      outcome: "succeeded",
      workflow_run_id: "r1",
      primary_session_id: null,
      session_ids: [],
      finished_at: "2026-11-27T10:30:00Z",
    });

  it("offers to open its draft pull request when it may, and opens it from the task", async () => {
    answers.get_delivery_publication = { publishable: true, publication: null };
    answers.publish_delivery = {
      work_item_id: "Delivery",
      project_id: "default",
      forge: "github",
      repository: "github.com/acme/shop",
      remote: "origin",
      remote_url: "git@github.com:acme/shop.git",
      branch: "sonata/delivery",
      target: "main",
      head_sha: null,
      title: null,
      body_sha256: null,
      state: "created",
      url: "https://github.com/acme/shop/pull/7",
      error: null,
      behind: false,
      created_at: "2026-11-27T11:00:00Z",
      updated_at: "2026-11-27T11:00:00Z",
    };
    await mount([delivery()]);
    await interact(async () => button("Delivery").click());
    expect(calls).toContainEqual(["get_delivery_publication", { taskId: "Delivery" }]);
    const drawer = host.querySelector("aside")!;
    expect(drawer.querySelector(".delivery-publication")?.textContent).toBe("Open a draft pull request");
    await interact(async () => button("Open a draft pull request").click());
    expect(calls).toContainEqual(["publish_delivery", { taskId: "Delivery", confirmCreate: false }]);
    expect(drawer.querySelector(".delivery-publication")?.textContent).toBe(
      "Draft pull request openedView it on GitHub",
    );
  });

  it("shows nothing of pull requests for a task that may not open one and never did", async () => {
    answers.get_delivery_publication = { publishable: false, publication: null };
    await mount([delivery()]);
    await interact(async () => button("Delivery").click());
    expect(host.querySelector(".delivery-publication")).toBeNull();
  });

  it("asks only for a finished task that a workflow ran with no parent", async () => {
    await mount([
      item("Plain", { state: "finished", primary_session_id: null, session_ids: [] }),
      item("Part", {
        state: "finished",
        parent_id: "Plain",
        workflow_run_id: "r2",
        primary_session_id: null,
        session_ids: [],
      }),
    ]);
    await interact(async () => button("Plain").click());
    await interact(async () => button("Part").click());
    expect(calls.some(([name]) => name === "get_delivery_publication")).toBe(false);
  });
});
