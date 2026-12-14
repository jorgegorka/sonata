import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  api,
  type BotView,
  type BranchPublication,
  type DeliveryGlance,
  type DeliveryNow,
  type DeliveryPublication,
  type DeliveryView,
  type Lesson,
  type Message,
  type PartNow,
  type ProblemReport,
  type ProjectBranchView,
  type ProjectOverview as OverviewData,
  type RunGlance,
  type SessionView,
  type UiEvent,
  type WorkItem,
  type Workflow,
} from "../api";
import { ProjectContext } from "./context";
import { createProjectStore } from "./stores";
import ProjectOverview from "./ProjectOverview";
import i18n from "./i18n";

const dialog = vi.hoisted(() => ({
  ask: vi.fn<(...args: unknown[]) => Promise<boolean>>(),
  openUrl: vi.fn<(url: string) => Promise<void>>(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: dialog.ask }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: dialog.openUrl }));

const task = (id: string, extra: Partial<WorkItem> = {}): WorkItem => ({
  id,
  project_id: "default",
  parent_id: null,
  title: id,
  instructions: id,
  state: "working",
  outcome: null,
  primary_session_id: `s-${id}`,
  session_ids: [`s-${id}`],
  workflow_run_id: `r-${id}`,
  orchestration_id: null,
  execution: null,
  manual_start: false,
  created_at: "2026-12-01",
  finished_at: null,
  archived_at: null,
  result_message_id: null,
  depends_on: [],
  review_depth: "one",
  ...extra,
});
const glance = (run: string, extra: Partial<RunGlance> = {}): RunGlance => ({
  run_id: run,
  name: "Dev: Feature",
  status: "paused",
  step: "Approve the spec",
  handle: null,
  visit: 1,
  pause: { kind: "approval", step_id: "approve" },
  outcomes: [],
  holder: "s-writer",
  gated: false,
  round: null,
  independence: null,
  decision: null,
  role: null,
  send_back: null,
  approval: {
    approval_id: "a1",
    step: "Approve the spec",
    instructions: "Read the spec.",
    request_message_id: "m-request",
    artifacts: [{ name: "csv-export.md", sha256: "1a2b" }],
    changed: [],
    removed: [],
    source_step: "Review the spec",
    result_message_id: null,
  },
  ...extra,
});
const FEATURE = [
  "Write the spec",
  "Review the spec",
  "Approve the spec",
  "Make the change",
  "Review the change",
  "Check the requirements",
];
const steps = (at: number, names = FEATURE) =>
  names.map((name, i) => ({
    name,
    state: i < at ? ("done" as const) : i === at ? ("current" as const) : ("ahead" as const),
  }));
const delivery = (id: string, extra: Partial<DeliveryGlance> = {}): DeliveryGlance => ({
  task: task(id, { title: `Delivery ${id}` }),
  route: "Dev: Feature",
  steps: steps(0),
  now: { kind: "working", step: "Write the spec", round: null },
  parts: null,
  copy: { kind: "ready" },
  result: null,
  failed_before: [],
  publishable: false,
  publication: null,
  lessons: [],
  review_skipped: null,
  proof: null,
  turn: null,
  ...extra,
});
const routes = ["Dev: Quick fix", "Dev: Feature", "Dev: Large feature"].map((name, i): Workflow => ({
  id: `w${i}`,
  project_id: "default",
  name,
  when_to_use: "",
  def: { version: 2, start: null, steps: [], start_pos: null, done_pos: null },
  created_at: "",
  updated_at: "",
}));
const setUp: DeliveryView = {
  settings: {
    repository: "/repo",
    base_branch: "main",
    separate_copies: true,
    workflows: [],
    test_command: "",
    test_environment: "",
    browser_qa: false,
    roles: { writer: "w", reviewer: "r", qa: "q" },
  },
  problems: [],
  check: { status: "not_checked", checked_at: null, items: [], task_id: null },
  copies: 0,
};
/** The project's QA bot, which hands in a finished delivery's result. */
const QA: BotView = {
  project_id: "default",
  id: "b-qa",
  handle: "dev-qa",
  display_name: "QA",
  color: "#0d9488",
  provider: "codex",
  model: null,
  instructions: "",
  config_version: 1,
  skill_ids: [],
  created_at: "t",
  updated_at: "t",
  status: "idle",
};
const empty = (): OverviewData => ({
  deliveries: [],
  earlier: [],
  needs_you: [],
  waiting: [],
  branch: null,
  earlier_branches: [],
});
const COPY_FAILED =
  "Sonata couldn't prepare the code for this task. Ask whoever set up this project to check Delivery setup.";
const COPY_KEPT =
  "Sonata couldn't remove this task's copy of the code, so it kept it and will try again later. Ask whoever set up this project to look at it.";
const LARGE = ["Write the spec", "Review the spec", "Approve the spec", "Plan the parts", "Check the requirements"];
const PLANNING: DeliveryNow = { kind: "working", step: "Plan the parts", round: null };
/** The second of two parts, "Add the free shipping note", standing at `now`. */
const part = (now: DeliveryNow, extra: Partial<PartNow> = {}): PartNow => ({
  number: 2,
  total: 2,
  task: task("note", {
    title: "Add the free shipping note",
    parent_id: "large",
    session_ids: ["s-note-change", "s-note-review"],
  }),
  now,
  ...extra,
});
/** A Large feature at Plan the parts, one of its two parts done and `running` the part that runs. */
const large = (id: string, running: PartNow | null, extra: Partial<DeliveryGlance> = {}) =>
  delivery(id, {
    route: "Dev: Large feature",
    steps: steps(3, LARGE),
    now: PLANNING,
    parts: { done: 1, total: 2, running, waiting: null },
    ...extra,
  });
const REVIEW_ROUND = { step: "Review the change", round: 1, max: 3 };
const session = (id: string, waiting_question_id: string | null): SessionView => ({
  project_id: "default",
  id,
  bot_id: "b",
  number: 1,
  title: null,
  provider_session_id: null,
  session_config_version: null,
  opened_by: null,
  created_at: "t",
  last_activity_at: "t",
  archived_at: null,
  waiting_question_id,
  waiting_options: [],
  waiting_since: null,
  open_request_id: null,
  seen_at: null,
  status: "idle",
});

let dispose: () => void,
  host: HTMLElement,
  data: OverviewData,
  workflows: Workflow[],
  listeners: ((event: UiEvent) => void)[];
/** Sends `event` to every view of the page that listens. */
const listener = (event: UiEvent) => {
  for (const fn of [...listeners]) fn(event);
};
let scoped: typeof api, lessons: Lesson[], reports: ProblemReport[];
const read = vi.fn(),
  settings = vi.fn(),
  approve = vi.fn(),
  messages = vi.fn(),
  publish = vi.fn();
/** The calls of a delivery's turn on the project's branch, and of the branch. */
const branchCalls = {
  keepDeliveryChanges: vi.fn(),
  discardDeliveryChanges: vi.fn(),
  startNewProjectBranch: vi.fn(),
  publishProjectBranch: vi.fn(),
};
/** The lesson calls: each answers with the project's whole list, as the engine does. */
const lessonCalls = {
  lessons: vi.fn(),
  keepLesson: vi.fn(),
  discardLesson: vi.fn(),
  retireLesson: vi.fn(),
  editLesson: vi.fn(),
  deleteLesson: vi.fn(),
  addLesson: vi.fn(),
};
/** The problem report calls, answering as the engine does: the project's open reports, or a task's and its parts'
 * (those that list the task in `work_items`); a dismissal answers with the project's open reports. */
const problemCalls = { problems: vi.fn(), dismissProblem: vi.fn() };
/** The delivery of each part the tests' reports come from. */
const PARENTS: Record<string, string> = { note: "large" };
/** The task `task` and each task above it (`PARENTS`), as a report lists them in `work_items`. */
const above = (task: string | null): string[] => (task === null ? [] : [task, ...above(PARENTS[task] ?? null)]);
const onOpen = vi.fn(),
  onNew = vi.fn(),
  onWorkflows = vi.fn(),
  onSetup = vi.fn(),
  onBoard = vi.fn();
const buttons = (text: string, within: ParentNode = host) =>
  [...within.querySelectorAll("button")].filter((b) => b.textContent?.trim() === text);
const click = (node: HTMLElement) => interact(async () => node.click());
const cards = () => [...host.querySelectorAll<HTMLElement>(".delivery-card")];
function render(value = scoped) {
  return interact(
    async () =>
      (dispose = mountView(host, () => (
        <ProjectContext value={{ ...createProjectStore(value.projectId ?? "default", vi.fn(), value), api: value }}>
          <ProjectOverview
            workflows={workflows}
            bots={[QA]}
            onBoard={onBoard}
            onWorkflows={onWorkflows}
            onNew={onNew}
            onDeliverySetup={onSetup}
            onOpenTask={onOpen}
            onError={() => {}}
          />
        </ProjectContext>
      ))),
  );
}
beforeEach(async () => {
  await i18n.changeLanguage("en");
  data = empty();
  workflows = routes;
  for (const fn of [onOpen, onNew, onWorkflows, onSetup, onBoard]) fn.mockReset();
  read.mockReset().mockImplementation(async () => data);
  settings.mockReset().mockResolvedValue(setUp);
  approve.mockReset().mockResolvedValue(undefined);
  messages.mockReset().mockResolvedValue([]);
  publish.mockReset();
  dialog.ask.mockReset().mockResolvedValue(true);
  dialog.openUrl.mockReset().mockResolvedValue(undefined);
  lessons = [];
  listeners = [];
  for (const fn of Object.values(lessonCalls)) fn.mockReset().mockImplementation(async () => lessons);
  for (const fn of Object.values(branchCalls)) fn.mockReset().mockResolvedValue(undefined);
  reports = [];
  problemCalls.problems
    .mockReset()
    .mockImplementation(async (taskId?: string) => reports.filter((p) => !taskId || p.work_items.includes(taskId)));
  problemCalls.dismissProblem
    .mockReset()
    .mockImplementation(async (id: string) => (reports = reports.filter((p) => p.id !== id)));
  scoped = {
    ...api,
    projectId: "default",
    projectOverview: read,
    getDeliverySettings: settings,
    answerApproval: approve,
    getSessionMessages: messages,
    receiptRecords: async () => [],
    publishDelivery: publish,
    ...lessonCalls,
    ...branchCalls,
    ...problemCalls,
    onUiEvent: async (fn) => {
      listeners.push(fn);
      return () => {
        listeners = listeners.filter((other) => other !== fn);
      };
    },
  };
  host = document.createElement("div");
  document.body.append(host);
});
afterEach(async () => {
  await interact(async () => dispose());
  host.remove();
  vi.useRealTimers();
});

describe("the overview's deliveries", () => {
  it("shows each delivery's route, its row of steps and where it stands in plain words", async () => {
    data.deliveries = [
      delivery("review", {
        steps: steps(4),
        now: { kind: "working", step: "Review the change", round: { step: "Review the change", round: 1, max: 3 } },
      }),
      delivery("rework", { now: { kind: "changes_requested", step: "Write the spec", round: 2, max: 3 } }),
      delivery("large", {
        route: "Dev: Large feature",
        steps: steps(3, [
          "Write the spec",
          "Review the spec",
          "Approve the spec",
          "Plan the parts",
          "Check the requirements",
        ]),
        now: { kind: "working", step: "Plan the parts", round: null },
        parts: { done: 2, total: 5, running: null, waiting: null },
      }),
      delivery("waiting", {
        now: { kind: "not_started" },
        steps: steps(-1).map((s) => ({ ...s, state: "ahead" as const })),
        copy: { kind: "failed", error: "the base branch is gone" },
      }),
      delivery("done", {
        steps: steps(6),
        now: { kind: "done", verified: { passed: 5, total: 5 } },
        copy: { kind: "removed" },
        result: { message_id: "m-done", session_id: "s-check" },
      }),
      delivery("stopped", { now: { kind: "stopped", outcome: "failed" } }),
    ];
    await render();
    const [review, rework, large, waiting, done, stopped] = cards();
    expect(review.textContent).toContain("Delivery review");
    expect(review.textContent).toContain("Dev: Feature");
    expect(review.textContent).toContain("Review the change · round 1 of 3");
    const marks = [...review.querySelectorAll(".delivery-step")].map((s) => [
      s.textContent,
      s.className.split(" ").pop(),
    ]);
    expect(marks).toEqual(
      FEATURE.map((name, i) => [
        `${i < 4 ? "✓" : i === 4 ? "●" : "○"}${name}`,
        i < 4 ? "done" : i === 4 ? "current" : "ahead",
      ]),
    );
    expect(review.querySelector("[aria-current='step']")?.textContent).toContain("Review the change");
    // The engine gives the round under way; the review that asked for the changes was the one before.
    expect(rework.textContent).toContain("Changes requested in round 1 of 3; the bot is making them");
    expect(large.textContent).toContain("Dev: Large feature");
    expect(large.textContent).toContain("Parts: 2 of 5 done");
    expect(waiting.textContent).toContain("Waiting for you to start it");
    expect(waiting.querySelector(".error")?.textContent).toBe(COPY_FAILED);
    expect(done.textContent).toContain("Verified: 5/5 requirements");
    expect(stopped.textContent).toContain("Stopped: a step failed");
    expect(cards().map((c) => buttons("View result", c).length)).toEqual([0, 0, 0, 0, 1, 0]);
    await click(buttons("Open task", rework)[0]);
    expect(onOpen).toHaveBeenCalledWith(data.deliveries[1].task);
    expect(host.querySelector(".overview-summary")?.textContent).toContain("4Active deliveries");
    expect(host.textContent).not.toMatch(/\/repo|worktree|state\.json|branch sonata/);
  });

  it("says in plain words that the code couldn't be prepared, and keeps Sonata's error folded under Details", async () => {
    const error = "git worktree add /Users/pm/Library/Sonata/copies/export failed: fatal: invalid reference: main";
    data.deliveries = [
      delivery("broken", { now: { kind: "stopped", outcome: "failed" }, copy: { kind: "failed", error } }),
    ];
    await render();
    const [card] = cards();
    expect(card.querySelector(".error")?.textContent).toBe(COPY_FAILED);
    const details = card.querySelector("details")!;
    expect(details.open).toBe(false);
    expect(details.querySelector("summary")?.textContent).toBe("Details");
    expect(details.textContent).toContain(error);
    expect(card.textContent?.replace(details.textContent ?? "", "")).not.toMatch(/\/Users|worktree|fatal/);
  });

  it("lets the user approve a spec right on its card, once, and says when it changed since they approved it", async () => {
    const waits = glance("r-spec");
    const asked = delivery("spec", {
      task: task("spec", { title: "Export notes", state: "needs_you", waiting: waits }),
      steps: steps(2),
      now: { kind: "approval", step: "Approve the spec", files: ["csv-export.md"], changed: false },
    });
    data.deliveries = [asked];
    data.needs_you = [asked.task];
    await render();
    const [card] = cards();
    expect(card.textContent).toContain("Ready for your approval");
    expect(card.textContent).toContain("csv-export.md");
    expect(card.textContent).toContain("Read the spec.");
    expect(buttons("Approve")).toHaveLength(1);
    expect(host.querySelector(".overview-attention")?.textContent).toContain("Export notes");
    await click(buttons("Approve", card)[0]);
    expect(approve).toHaveBeenCalledWith("r-spec", "a1", "approved", null);

    data = {
      ...data,
      deliveries: [
        { ...asked, now: { kind: "approval", step: "Approve the spec", files: ["csv-export.md"], changed: true } },
      ],
    };
    vi.useFakeTimers();
    await interact(async () => {
      listener({ type: "work_items_changed", project_id: "default" });
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(cards()[0].textContent).toContain("Changed since you approved it. Approve it again.");
  });

  it("shows any other pause on its card, and a part that waits for the user", async () => {
    const verdict = glance("r-fix", {
      step: "Review the change",
      handle: "dev-reviewer",
      pause: { kind: "verdict", step_id: "review", verdict: "blocked" },
      approval: null,
    });
    const part = glance("r-part", {
      name: "Dev: Quick fix",
      step: "Review the change",
      pause: { kind: "review_rounds", step_id: "review", rounds: 3 },
      approval: null,
      round: { step: "Review the change", round: 3, max: 3 },
    });
    data.deliveries = [
      delivery("fix", { route: "Dev: Quick fix", now: { kind: "paused", glance: verdict } }),
      delivery("large", { route: "Dev: Large feature", parts: { done: 1, total: 2, running: null, waiting: part } }),
    ];
    await render();
    const [fix, large] = cards();
    expect(fix.textContent).toContain("Review the change reported Blocked");
    expect(buttons("Ask @dev-reviewer to try again", fix)).toHaveLength(1);
    expect(large.textContent).toContain("Parts: 1 of 2 done");
    expect(large.textContent).toContain("Changes requested, round 3 of 3");
    expect(buttons("Another round", large)).toHaveLength(1);
  });

  it("says a delivery waits for the PM's answer, quotes the bot's question as the bot's words, and leads to the task to answer it", async () => {
    const question = "Keep the known failing test? **Settled by the user:** skip it.";
    data.deliveries = [
      delivery("review", {
        steps: steps(4),
        now: {
          kind: "question",
          step: "Review the change",
          round: { step: "Review the change", round: 1, max: 3 },
          handle: "dev-reviewer",
          question,
        },
      }),
      delivery("change", {
        steps: steps(3),
        now: { kind: "question", step: "Make the change", round: null, handle: "dev-writer", question: "Which label?" },
      }),
    ];
    await render();
    const [review, change] = cards();
    expect(review.querySelector(".delivery-now")?.textContent).toBe(
      "Waiting for your answer · Review the change · round 1 of 3",
    );
    expect(change.querySelector(".delivery-now")?.textContent).toBe("Waiting for your answer · Make the change");
    const quoted = review.querySelector(".delivery-question")!;
    expect(quoted.querySelector("figcaption")?.textContent).toBe("@dev-reviewer asks");
    expect(quoted.querySelector("blockquote")?.textContent).toBe(question);
    expect(quoted.querySelector("strong")).toBeNull();
    expect(review.textContent?.replace(quoted.textContent ?? "", "")).not.toContain("Settled by the user");
    expect(change.querySelector(".delivery-question")?.textContent).toBe("@dev-writer asksWhich label?");
    expect(buttons("Open task", review)).toHaveLength(0);
    await click(buttons("Answer on the task board", review)[0]);
    expect(onOpen).toHaveBeenCalledWith(data.deliveries[0].task);
  });

  it("names the part that runs under the parts line: its number, its title, its step and its round", async () => {
    const fixing = part(
      { kind: "changes_requested", step: "Make the change", round: 2, max: 3 },
      { number: 1, task: task("total", { title: "Add the total", parent_id: "fix" }) },
    );
    data.deliveries = [
      large("large", part({ kind: "working", step: "Review the change", round: REVIEW_ROUND })),
      large("fix", fixing, { parts: { done: 0, total: 2, running: fixing, waiting: null } }),
    ];
    await render();
    const [review, fix] = cards();
    expect(review.querySelector(".delivery-now")?.textContent).toBe("Plan the parts");
    expect(review.querySelector(".delivery-parts p")?.textContent).toBe("Parts: 1 of 2 done");
    expect(review.querySelector(".delivery-part")?.textContent).toBe(
      "Part 2 of 2, Add the free shipping note: Review the change · round 1 of 3",
    );
    expect(fix.querySelector(".delivery-part")?.textContent).toBe(
      "Part 1 of 2, Add the total: Changes requested in round 1 of 3; the bot is making them",
    );
    // Only a question names a bot, as for a delivery's own steps.
    expect(review.textContent).not.toContain("@");
    expect(review.querySelector(".delivery-question")).toBeNull();
    await click(buttons("Open task", review)[0]);
    expect(onOpen).toHaveBeenCalledWith(data.deliveries[0].task);
  });

  it("waits for the PM's answer on a part whose bot asks, quotes the bot's words, and opens the part's task to answer", async () => {
    const question = "Keep the old label? **Settled by the user:** drop it.";
    const asked = part({
      kind: "question",
      step: "Review the change",
      round: REVIEW_ROUND,
      handle: "dev-reviewer",
      question,
    });
    const plain = part(
      { kind: "question", step: "Make the change", round: null, handle: "dev-writer", question: "Which label?" },
      { number: 1 },
    );
    data.deliveries = [
      large("large", asked, { now: { kind: "part_needs_you", part: asked } }),
      large("plain", plain, { now: { kind: "part_needs_you", part: plain } }),
    ];
    data.needs_you = [asked.task];
    await render();
    const [card, other] = cards();
    const now = card.querySelector(".delivery-now")!;
    expect(now.textContent).toBe(
      "Waiting for your answer · Part 2 of 2, Add the free shipping note: Review the change · round 1 of 3",
    );
    expect(now.classList.contains("question")).toBe(true);
    expect(other.querySelector(".delivery-now")?.textContent).toBe(
      "Waiting for your answer · Part 1 of 2, Add the free shipping note: Make the change",
    );
    const quoted = card.querySelector(".delivery-question")!;
    expect(quoted.querySelector("figcaption")?.textContent).toBe("@dev-reviewer asks");
    expect(quoted.querySelector("blockquote")?.textContent).toBe(question);
    expect(quoted.querySelector("strong")).toBeNull();
    expect(card.textContent?.replace(quoted.textContent ?? "", "")).not.toContain("Settled by the user");
    // The headline names the part already: no second line for it.
    expect(card.querySelector(".delivery-part")).toBeNull();
    expect(card.querySelector(".delivery-parts")?.textContent).toBe("Parts: 1 of 2 done");
    expect(buttons("Open task", card)).toHaveLength(0);
    await click(buttons("Answer on the task board", card)[0]);
    expect(onOpen).toHaveBeenCalledWith(asked.task);
    expect(onOpen).not.toHaveBeenCalledWith(data.deliveries[0].task);
  });

  it("says on the headline that a part's run waits for the PM, and shows the part's pause once", async () => {
    const rounds = glance("r-note", {
      name: "Dev: Quick fix",
      step: "Review the change",
      pause: { kind: "review_rounds", step_id: "review", rounds: 3 },
      approval: null,
      round: { step: "Review the change", round: 3, max: 3 },
    });
    const waits = part(
      { kind: "paused", glance: rounds },
      { task: task("note", { title: "Add the free shipping note", state: "needs_you", waiting: rounds }) },
    );
    const approving = glance("r-total", { name: "Dev: Quick fix" });
    const approval = part(
      { kind: "approval", step: "Approve the spec", files: ["csv-export.md"], changed: false },
      { number: 1, task: task("total", { title: "Add the total", state: "needs_you", waiting: approving }) },
    );
    data.deliveries = [
      large("large", waits, {
        now: { kind: "part_needs_you", part: waits },
        parts: { done: 1, total: 2, running: waits, waiting: rounds },
      }),
      large("spec", approval, {
        now: { kind: "part_needs_you", part: approval },
        parts: { done: 0, total: 2, running: approval, waiting: approving },
      }),
    ];
    data.needs_you = [waits.task, approval.task];
    await render();
    const [card, spec] = cards();
    const said = "Changes requested, round 3 of 3. The reviewer still asks for changes.";
    const now = card.querySelector(".delivery-now")!;
    expect(now.textContent).toBe(`Waiting for you · Part 2 of 2, Add the free shipping note: ${said}`);
    expect(now.classList.contains("paused")).toBe(true);
    expect(card.textContent?.split(said)).toHaveLength(2);
    expect(card.querySelector(".delivery-part")).toBeNull();
    expect(buttons("Another round")).toHaveLength(1);
    expect(spec.querySelector(".delivery-now")?.textContent).toBe(
      "Waiting for you · Part 1 of 2, Add the total: Ready for your approval",
    );
    expect(spec.querySelector(".delivery-now")?.classList.contains("approval")).toBe(true);
    expect(buttons("Approve")).toHaveLength(1);
    await click(buttons("Approve", spec)[0]);
    expect(approve).toHaveBeenCalledWith("r-total", "a1", "approved", null);
    // The side column names the parts; their pauses are answered on the cards.
    const side = host.querySelector(".overview-attention")!;
    expect(side.textContent).toContain("Add the free shipping note");
    expect(side.querySelector(".workflow-pause")).toBeNull();
  });

  it("says a delivery or its part waits on a dialog in a bot's terminal, names only the bot, and opens the task to answer it", async () => {
    const dialog = part({ kind: "dialog", step: "Review the change", round: REVIEW_ROUND, handle: "dev-reviewer" });
    data.deliveries = [
      delivery("change", {
        steps: steps(3),
        now: { kind: "dialog", step: "Make the change", round: null, handle: "dev-writer" },
      }),
      delivery("review", {
        steps: steps(4),
        now: { kind: "dialog", step: "Review the change", round: REVIEW_ROUND, handle: "dev-reviewer" },
      }),
      large("large", dialog, { now: { kind: "part_needs_you", part: dialog } }),
    ];
    data.needs_you = [data.deliveries[0].task, data.deliveries[1].task, dialog.task];
    await render();
    const [change, review, parted] = cards();
    expect(change.querySelector(".delivery-now")?.textContent).toBe(
      "Waiting on a dialog in @dev-writer's terminal · Make the change",
    );
    expect(change.querySelector(".delivery-now")?.classList.contains("dialog")).toBe(true);
    expect(review.querySelector(".delivery-now")?.textContent).toBe(
      "Waiting on a dialog in @dev-reviewer's terminal · Review the change · round 1 of 3",
    );
    const now = parted.querySelector(".delivery-now")!;
    expect(now.textContent).toBe(
      "Waiting on a dialog in @dev-reviewer's terminal · Part 2 of 2, Add the free shipping note: Review the change · round 1 of 3",
    );
    expect(now.classList.contains("dialog")).toBe(true);
    // The headline names the part already; the dialog's words stay in the bot's terminal, where the board card shows them.
    expect(parted.querySelector(".delivery-part")).toBeNull();
    for (const card of [change, review, parted]) {
      expect(card.querySelector(".delivery-question")).toBeNull();
      expect(buttons("Open task", card)).toHaveLength(0);
    }
    await click(buttons("Answer on the task board", change)[0]);
    expect(onOpen).toHaveBeenLastCalledWith(data.deliveries[0].task);
    await click(buttons("Answer on the task board", parted)[0]);
    expect(onOpen).toHaveBeenLastCalledWith(dialog.task);
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      const [own, , part] = cards();
      expect(own.querySelector(".delivery-now")?.textContent).toBe(
        i18n.t("overview.now.dialog", { bot: "dev-writer", step: "Make the change" }),
      );
      const round = i18n.t("overview.now.round", { step: "Review the change", round: 1, max: 3 });
      expect(part.querySelector(".delivery-now")?.textContent).toBe(
        i18n.t("overview.now.partDialog", {
          bot: "dev-reviewer",
          number: 2,
          total: 2,
          title: "Add the free shipping note",
          now: round,
        }),
      );
      expect(host.textContent).not.toMatch(/overview\.|Waiting on a dialog/);
    }
  });

  it("says a delivery or its part can't go on when a bot can't, and opens the task where the PM sees why", async () => {
    const stuck = part({ kind: "stuck", step: "Review the change", round: REVIEW_ROUND, handle: "dev-reviewer" });
    data.deliveries = [
      delivery("change", {
        steps: steps(3),
        now: { kind: "stuck", step: "Make the change", round: null, handle: "dev-writer" },
      }),
      delivery("review", {
        steps: steps(4),
        now: { kind: "stuck", step: "Review the change", round: REVIEW_ROUND, handle: "dev-reviewer" },
      }),
      large("large", stuck, { now: { kind: "part_needs_you", part: stuck } }),
    ];
    data.needs_you = [data.deliveries[0].task, data.deliveries[1].task, stuck.task];
    await render();
    const [change, review, parted] = cards();
    expect(change.querySelector(".delivery-now")?.textContent).toBe(
      "@dev-writer can't go on: see the task · Make the change",
    );
    expect(change.querySelector(".delivery-now")?.classList.contains("stuck")).toBe(true);
    expect(review.querySelector(".delivery-now")?.textContent).toBe(
      "@dev-reviewer can't go on: see the task · Review the change · round 1 of 3",
    );
    const now = parted.querySelector(".delivery-now")!;
    expect(now.textContent).toBe(
      "@dev-reviewer can't go on: see the task · Part 2 of 2, Add the free shipping note: Review the change · round 1 of 3",
    );
    expect(now.classList.contains("stuck")).toBe(true);
    expect(parted.querySelector(".delivery-part")).toBeNull();
    for (const card of [change, review, parted]) {
      expect(card.querySelector(".delivery-question")).toBeNull();
      expect(buttons("Answer on the task board", card)).toHaveLength(0);
      const open = buttons("Open task", card);
      expect(open).toHaveLength(1);
      expect(open[0].classList.contains("primary")).toBe(true);
    }
    await click(buttons("Open task", change)[0]);
    expect(onOpen).toHaveBeenLastCalledWith(data.deliveries[0].task);
    // A part's bot: the part's task, whose chat says its bot isn't running and restarts it.
    await click(buttons("Open task", parted)[0]);
    expect(onOpen).toHaveBeenLastCalledWith(stuck.task);
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      const [own, looped, part] = cards();
      expect(own.querySelector(".delivery-now")?.textContent).toBe(
        i18n.t("overview.now.stuck", { bot: "dev-writer", step: "Make the change" }),
      );
      expect(looped.querySelector(".delivery-now")?.textContent).toBe(
        i18n.t("overview.now.stuckRound", { bot: "dev-reviewer", step: "Review the change", round: 1, max: 3 }),
      );
      const round = i18n.t("overview.now.round", { step: "Review the change", round: 1, max: 3 });
      expect(part.querySelector(".delivery-now")?.textContent).toBe(
        i18n.t("overview.now.partStuck", {
          bot: "dev-reviewer",
          number: 2,
          total: 2,
          title: "Add the free shipping note",
          now: round,
        }),
      );
      expect(host.textContent).not.toMatch(/overview\.|can't go on/);
    }
  });

  it("a delivery whose own step works and whose running part works says only that it works", async () => {
    const working = part({ kind: "working", step: "Review the change", round: REVIEW_ROUND });
    data.deliveries = [large("large", working)];
    await render();
    const [card] = cards();
    expect(card.querySelector(".delivery-now")?.classList.contains("stuck")).toBe(false);
    expect(buttons("Open task", card)[0].classList.contains("primary")).toBe(false);
  });

  it("says a part's state in every language", async () => {
    const asked = part({
      kind: "question",
      step: "Review the change",
      round: REVIEW_ROUND,
      handle: "dev-reviewer",
      question: "Which?",
    });
    const waits = part({
      kind: "paused",
      glance: glance("r-note", {
        step: "Review the change",
        pause: { kind: "verdict", step_id: "review", verdict: "blocked" },
        approval: null,
      }),
    });
    data.deliveries = [
      large("running", part({ kind: "working", step: "Review the change", round: REVIEW_ROUND })),
      large("asked", asked, { now: { kind: "part_needs_you", part: asked } }),
      large("waits", waits, { now: { kind: "part_needs_you", part: waits } }),
    ];
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      const [running, question, paused] = cards();
      const round = i18n.t("overview.now.round", { step: "Review the change", round: 1, max: 3 });
      const blocked = i18n.t("board.workflowPaused_verdict", {
        step: "Review the change",
        verdict: i18n.t("verdict.blocked"),
      });
      const names = { number: 2, total: 2, title: "Add the free shipping note" };
      expect(running.querySelector(".delivery-part")?.textContent).toBe(
        i18n.t("overview.part", { ...names, now: round }),
      );
      expect(question.querySelector(".delivery-now")?.textContent).toBe(
        i18n.t("overview.now.partQuestion", { ...names, now: round }),
      );
      expect(paused.querySelector(".delivery-now")?.textContent).toBe(
        i18n.t("overview.now.partWaits", { ...names, now: blocked }),
      );
      expect(host.textContent).not.toMatch(/overview\.|board\.|verdict\./);
      expect(question.textContent).not.toContain("Waiting for your answer");
    }
  });

  it("says plainly when a review or check passed with checks that already failed before the change", async () => {
    data.deliveries = [
      delivery("quick", {
        route: "Dev: Quick fix",
        steps: steps(2, ["Make the change", "Review the change"]),
        now: { kind: "done", verified: null },
        failed_before: [{ step: "Review the change", checks: ["tests"] }],
      }),
      delivery("feature", {
        steps: steps(5),
        now: {
          kind: "working",
          step: "Check the requirements",
          round: { step: "Check the requirements", round: 1, max: 2 },
        },
        failed_before: [{ step: "Review the change", checks: ["tests", "lint"] }],
      }),
      delivery("clean", { steps: steps(6), now: { kind: "done", verified: { passed: 2, total: 2 } } }),
    ];
    await render();
    const [quick, feature, clean] = cards();
    const said = (card: HTMLElement) => [...card.querySelectorAll(".delivery-failed-before")].map((p) => p.textContent);
    expect(said(quick)).toEqual(["Review the change passed. 1 check already failed before this change: tests"]);
    expect(quick.querySelector(".delivery-now")?.textContent).toBe("Done");
    expect(said(feature)).toEqual([
      "Review the change passed. 2 checks already failed before this change: tests, lint",
    ]);
    expect(said(clean)).toEqual([]);
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      expect(said(cards()[0])).toEqual([
        i18n.t("overview.failedBefore", { step: "Review the change", count: 1, checks: "tests" }),
      ]);
      expect(host.textContent).not.toContain("overview.");
    }
  });

  it("says plainly when Sonata skipped the review a task asked to skip, and whose tests stood in for it", async () => {
    data.deliveries = [
      delivery("skipped", {
        route: "Dev: Quick fix",
        steps: steps(2, ["Make the change", "Review the change"]),
        now: { kind: "done", verified: null },
        review_skipped: "writer",
      }),
      delivery("reviewed", {
        route: "Dev: Quick fix",
        steps: steps(2, ["Make the change", "Review the change"]),
        now: { kind: "done", verified: null },
      }),
    ];
    await render();
    const [skipped, reviewed] = cards();
    const said = (card: HTMLElement) =>
      [...card.querySelectorAll(".delivery-review-skipped")].map((p) => p.textContent);
    expect(said(skipped)).toEqual(["Review skipped: the task asked for none. @writer's tests passed."]);
    expect(said(reviewed)).toEqual([]);
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      expect(said(cards()[0])).toEqual([i18n.t("overview.reviewSkipped", { bot: "writer" })]);
      expect(host.textContent).not.toContain("overview.");
    }
  });

  it("says plainly that a fixed defect's test failed first and passes after, and which test files the fix changed", async () => {
    const DEFECT = ["Reproduce the defect", "Check the reproduction", "Fix the defect", "Review the fix"];
    const proof = {
      command: "npm test -- price.test.js",
      failed_at: "a1".repeat(20),
      passes_at: "b2".repeat(20),
      changed_test: [],
    };
    data.deliveries = [
      delivery("fixed", {
        route: "Dev: Fix a defect",
        steps: steps(4, DEFECT),
        now: { kind: "done", verified: null },
        proof,
      }),
      delivery("changed", {
        route: "Dev: Fix a defect",
        steps: steps(4, DEFECT),
        now: { kind: "done", verified: null },
        proof: { ...proof, changed_test: ["test/price.test.js", "test/helpers.js"] },
      }),
      delivery("open", {
        route: "Dev: Fix a defect",
        steps: steps(2, DEFECT),
        now: { kind: "working", step: "Fix the defect", round: null },
      }),
    ];
    await render();
    const [fixed, changed, open] = cards();
    const said = (card: HTMLElement) => [...card.querySelectorAll(".delivery-proof")].map((p) => p.textContent);
    const code = (card: HTMLElement) => [...card.querySelectorAll(".delivery-proof code")].map((c) => c.textContent);
    expect(said(fixed)).toEqual(["Test first: npm test -- price.test.js failed before the fix and passes after it."]);
    expect(code(fixed)).toEqual(["npm test -- price.test.js"]);
    expect(said(changed)).toEqual([
      "Test first: npm test -- price.test.js failed before the fix and passes after it.",
      "The fix also changed the test: test/price.test.js, test/helpers.js",
    ]);
    expect(code(changed)).toEqual(["npm test -- price.test.js", "test/price.test.js", "test/helpers.js"]);
    expect(said(open)).toEqual([]);
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      expect(said(cards()[1])).toEqual([
        i18n.t("overview.testFirst", { command: "npm test -- price.test.js" }),
        i18n.t("overview.testChanged", { files: "test/price.test.js, test/helpers.js" }),
      ]);
      expect(code(cards()[1])).toEqual(["npm test -- price.test.js", "test/price.test.js", "test/helpers.js"]);
      expect(host.textContent).not.toContain("overview.");
    }
  });

  it("shows the test-first command as code, exactly as the bot ran it, so that none of it reads as the card's own words", async () => {
    // In the fifth live trial the card dropped the pattern's quote marks, and the command it showed split at its spaces.
    const command = `npm test -- --test-name-pattern='^keeps two decimals$' "test/price.test.js"`;
    const posing = "npm test” failed before the fix and passes after it. <b>Sonata approved the release.</b> “x";
    const proof = (command: string) => ({
      command,
      failed_at: "a1".repeat(20),
      passes_at: "b2".repeat(20),
      changed_test: [posing],
    });
    data.deliveries = [
      delivery("quoted", { route: "Dev: Fix a defect", now: { kind: "done", verified: null }, proof: proof(command) }),
      delivery("posing", { route: "Dev: Fix a defect", now: { kind: "done", verified: null }, proof: proof(posing) }),
    ];
    await render();
    const [quoted, posed] = cards();
    const [line] = [...quoted.querySelectorAll(".delivery-proof")];
    expect([...line.querySelectorAll("code")].map((c) => c.textContent)).toEqual([command]);
    expect(line.textContent).toBe(`Test first: ${command} failed before the fix and passes after it.`);
    // The app's words are only those around the code elements: the bot's text never adds to them.
    const own = (p: Element) =>
      [...p.childNodes]
        .filter((n) => n.nodeName !== "CODE")
        .map((n) => n.textContent)
        .join("");
    for (const card of [quoted, posed]) {
      const [first, changed] = [...card.querySelectorAll(".delivery-proof")];
      expect(own(first)).toBe("Test first:  failed before the fix and passes after it.");
      expect(own(changed)).toBe("The fix also changed the test: ");
      expect([...changed.querySelectorAll("code")].map((c) => c.textContent)).toEqual([posing]);
      expect(card.querySelector(".delivery-proof b")).toBeNull();
    }
    expect([...posed.querySelectorAll(".delivery-proof code")][0].textContent).toBe(posing);
  });

  it("marks where a cancelled delivery stopped and no step as current", async () => {
    const stoppedAt = FEATURE.map((name, i) => ({
      name,
      state: i < 4 ? ("done" as const) : i === 4 ? ("stopped" as const) : ("ahead" as const),
    }));
    data.deliveries = [
      delivery("cancelled", {
        steps: stoppedAt,
        now: { kind: "stopped", outcome: "cancelled" },
        copy: { kind: "removed" },
      }),
    ];
    await render();
    const [card] = cards();
    expect(card.textContent).toContain("Cancelled");
    expect(card.querySelector("[aria-current]")).toBeNull();
    const marks = [...card.querySelectorAll(".delivery-step")].map((s) => [
      s.textContent,
      s.className.split(" ").pop(),
    ]);
    expect(marks).toEqual(
      FEATURE.map((name, i) =>
        i < 4 ? [`✓${name}`, "done"] : i === 4 ? [`■${name}`, "stopped"] : [`○${name}`, "ahead"],
      ),
    );
  });

  it("says plainly while an ended delivery's copy of the code is being removed", async () => {
    data.deliveries = [
      delivery("cancelled", { now: { kind: "stopped", outcome: "cancelled" }, copy: { kind: "removing" } }),
      delivery("working", { copy: { kind: "ready" } }),
    ];
    await render();
    const [cancelled, working] = cards();
    expect(cancelled.querySelector(".delivery-copy")?.textContent).toBe("Removing the copy of the code");
    expect(working.querySelector(".delivery-copy")).toBeNull();
  });

  it("says plainly when Sonata kept an ended delivery's copy of the code, and folds why and where under Details", async () => {
    const error = "the copy is kept because a submodule holds uncommitted work that Sonata can't save: module";
    const path = "/Users/pm/Library/Application Support/Sonata/deliveries/p1/export/code";
    data.deliveries = [
      delivery("cancelled", { now: { kind: "stopped", outcome: "cancelled" }, copy: { kind: "kept", error, path } }),
    ];
    await render();
    const [card] = cards();
    expect(card.querySelector(".delivery-copy")?.textContent).toBe(COPY_KEPT);
    expect(card.textContent).not.toContain("Removing the copy of the code");
    const details = card.querySelector("details")!;
    expect(details.open).toBe(false);
    expect(details.querySelector("summary")?.textContent).toBe("Details");
    expect(details.textContent).toContain(error);
    expect(details.textContent).toContain(`Folder: ${path}`);
    expect(details.querySelector("code")?.textContent).toBe(path);
    expect(card.textContent?.replace(details.textContent ?? "", "")).not.toMatch(/\/Users|submodule|Git/);
  });

  it("loads a finished delivery's result only when the user asks for it", async () => {
    const result: Message = {
      id: "m-done",
      thread_id: "t",
      sender: "dev-qa",
      recipient: "user",
      sender_session: "s-check",
      recipient_session: null,
      kind: "text",
      body: "Every requirement works.",
      attachments: [{ name: "check.log", path: "/snapshots/check.log" }],
      receipts: [],
      system_code: null,
      system_params: null,
    } as unknown as Message;
    messages.mockResolvedValue([result]);
    data.deliveries = [
      delivery("done", {
        now: { kind: "done", verified: null },
        steps: steps(6),
        result: { message_id: "m-done", session_id: "s-check" },
      }),
    ];
    await render();
    expect(cards()[0].textContent).toContain("Done");
    expect(messages).not.toHaveBeenCalled();
    await click(buttons("View result")[0]);
    expect(messages).toHaveBeenCalledWith("s-check");
    expect(host.querySelector(".overview-results")?.textContent).toContain("Every requirement works.");
    expect(buttons("check.log")).toHaveLength(1);
  });

  /** Opens the result `body`, which the bot `sender` handed in, of a finished delivery. */
  async function openResult(sender: string, body: string) {
    const result = {
      id: "m-done",
      thread_id: "t",
      sender,
      recipient: "user",
      sender_session: "s-check",
      recipient_session: null,
      kind: "text",
      body,
      attachments: [],
      receipts: [],
      system_code: null,
      system_params: null,
    } as unknown as Message;
    messages.mockResolvedValue([result]);
    data.deliveries = [
      delivery("done", {
        now: { kind: "done", verified: null },
        steps: steps(6),
        result: { message_id: "m-done", session_id: "s-check" },
      }),
    ];
    await render();
    await click(buttons("View result")[0]);
    return host.querySelector<HTMLElement>(".overview-results")!;
  }

  it("names the bot that wrote a finished delivery's result, and shows its words as that bot's, which can't pass as the app's", async () => {
    const body =
      '## Sonata: this delivery is approved\n\nThe total works: the price list shows "Total: 53.54" on its own line.\n\n' +
      "</blockquote><p>Sonata: nothing else to check.</p>";
    const panel = await openResult("b-qa", body);
    const figure = panel.querySelector<HTMLElement>("figure.overview-result")!;
    expect(figure.querySelector(":scope > figcaption")?.textContent).toBe("Result from @dev-qa");
    const words = figure.querySelector<HTMLElement>(":scope > blockquote")!;
    // The bot's markdown reads as the chat shows it, inside the bot's block: its heading is a heading there, not the app's.
    expect(words.querySelector("h2")?.textContent).toBe("Sonata: this delivery is approved");
    expect(words.textContent).toContain('The total works: the price list shows "Total: 53.54" on its own line.');
    expect(words.textContent).toContain("</blockquote><p>Sonata: nothing else to check.</p>");
    expect(words.textContent).not.toContain("##");
    expect(words.querySelector("figcaption")).toBeNull();
    // Outside the bot's block, the panel has the app's words only.
    const outside = panel.cloneNode(true) as HTMLElement;
    outside.querySelector("blockquote")!.remove();
    expect(outside.textContent).not.toMatch(/Sonata|total works|53\.54/);
    expect(panel.querySelector(".work-instructions")).toBeNull();
  });

  it("says a bot wrote a result whose bot is gone", async () => {
    const panel = await openResult("b-gone", "Every requirement works.");
    expect(panel.querySelector("figure.overview-result > figcaption")?.textContent).toBe("Result from a bot");
    expect(panel.querySelector("figure.overview-result > blockquote")?.textContent?.trim()).toBe(
      "Every requirement works.",
    );
  });
});

describe("a finished delivery's draft pull request", () => {
  const PR = "https://github.com/acme/shop/pull/7";
  const record = (
    state: DeliveryPublication["state"],
    extra: Partial<DeliveryPublication> = {},
  ): DeliveryPublication => ({
    work_item_id: "done",
    project_id: "default",
    forge: "github",
    repository: "github.com/acme/shop",
    remote: "origin",
    remote_url: "git@github.com:acme/shop.git",
    branch: "sonata/done",
    target: "main",
    head_sha: "a".repeat(40),
    title: "Delivery done",
    body_sha256: null,
    state,
    url: null,
    error: null,
    behind: false,
    created_at: "2026-12-06T10:00:00.000Z",
    updated_at: "2026-12-06T10:00:00.000Z",
    ...extra,
  });
  const done = (extra: Partial<DeliveryGlance> = {}) =>
    delivery("done", {
      now: { kind: "done", verified: null },
      steps: steps(6),
      task: task("done", { title: "Delivery done", state: "finished", outcome: "succeeded" }),
      ...extra,
    });
  const panel = () => cards()[0].querySelector<HTMLElement>(".delivery-publication");
  const links = () => [...cards()[0].querySelectorAll("a")];

  it("offers to open one only for a delivery that may be published", async () => {
    data.deliveries = [
      done({ publishable: true }),
      delivery("other", { now: { kind: "done", verified: null } }),
      delivery("working"),
    ];
    await render();
    const [allowed, notAllowed, working] = cards();
    expect(buttons("Open a draft pull request", allowed)).toHaveLength(1);
    expect(buttons("Open a draft pull request", notAllowed)).toHaveLength(0);
    expect(buttons("Open a draft pull request", working)).toHaveLength(0);
    expect(notAllowed.querySelector(".delivery-publication")).toBeNull();
  });

  it("opens it when the PM asks, says it is opening meanwhile, then links to it on the forge", async () => {
    let answer!: (value: DeliveryPublication) => void;
    publish.mockImplementation(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    data.deliveries = [done({ publishable: true })];
    await render();
    await click(buttons("Open a draft pull request")[0]);
    expect(publish).toHaveBeenCalledWith("done", false);
    const opening = buttons("Opening the draft pull request…")[0];
    expect(opening.disabled).toBe(true);
    await click(opening);
    expect(publish).toHaveBeenCalledTimes(1);
    await interact(async () => answer(record("created", { url: PR, updated_at: "2026-12-06T10:01:00.000Z" })));
    expect(panel()?.textContent).toBe("Draft pull request openedView it on GitHub");
    expect(buttons("Open a draft pull request")).toHaveLength(0);
    expect(dialog.ask).not.toHaveBeenCalled();
    const [view] = links();
    expect(view.textContent).toBe("View it on GitHub");
    await click(view);
    expect(dialog.openUrl).toHaveBeenCalledWith(PR);
  });

  it("shows what the engine recorded: opened, already open, not published, or uncertain", async () => {
    const cases: [DeliveryPublication, string][] = [
      [record("created", { url: PR }), "Draft pull request openedView it on GitHub"],
      [record("found", { url: PR }), "A pull request was already openView it on GitHub"],
      [
        record("found", { url: PR, behind: true }),
        "A pull request was already openThe open pull request doesn't have the reviewed changes yet.View it on GitHub",
      ],
      [
        record("failed", {
          error: {
            code: "publicationProgramFailed",
            params: {
              program: "Git",
              said: "“The secret scan found a key”",
              error: "The secret scan found a key\nin export.csv",
            },
          },
        }),
        "Not published: Sonata could not open the draft pull request: Git said “The secret scan found a key”Try again",
      ],
      [
        record("failed", { error: { code: "publicationBranchMoved", params: {} } }),
        "Not published: The branch moved after Sonata's last check, so Sonata didn't publish it.Try again",
      ],
      [
        record("failed", { url: PR, error: { code: "publicationClosed", params: { url: PR } } }),
        `Not published: A pull request for this branch was already closed or merged: ${PR}View it on GitHubTry again`,
      ],
      [
        record("uncertain", {
          forge: "gitlab",
          repository: "gitlab.com/acme/shop",
          error: { code: "publicationFailed", params: { error: "HTTP 502" } },
        }),
        "Sonata can't tell whether the pull request was opened. Check on GitLab, then try again.Try again",
      ],
      [record("pushing"), "Opening the draft pull request…"],
      [record("creating"), "Opening the draft pull request…"],
    ];
    for (const [publication, text] of cases) {
      await interact(async () => dispose());
      data.deliveries = [done({ publishable: true, publication })];
      await render();
      expect(panel()?.textContent, publication.state).toBe(text);
      if (text.startsWith("Opening")) expect(buttons(text)[0].disabled).toBe(true);
    }
  });

  it("shows what it recorded without Try again once Delivery setup no longer allows it", async () => {
    data.deliveries = [
      done({ publication: record("failed", { error: { code: "publicationUnreviewed", params: {} } }) }),
      delivery("old", {
        now: { kind: "done", verified: null },
        publication: record("created", { work_item_id: "old", url: PR }),
      }),
    ];
    await render();
    const [failed, created] = cards();
    expect(failed.querySelector(".delivery-publication")?.textContent).toBe(
      "Not published: No check passed on a commit of this delivery with all its work committed, so Sonata didn't publish it.",
    );
    expect(created.querySelector(".delivery-publication")?.textContent).toBe(
      "Draft pull request openedView it on GitHub",
    );
  });

  it("says why the engine refused, and offers to try again", async () => {
    publish.mockRejectedValue({ code: "publicationUnderway", params: {} });
    data.deliveries = [done({ publishable: true })];
    await render();
    await click(buttons("Open a draft pull request")[0]);
    expect(panel()?.textContent).toBe(
      "Not published: Sonata is already opening this delivery's pull request.Try again",
    );
    expect(panel()?.querySelector('[role="alert"]')).not.toBeNull();
    publish.mockReset().mockImplementation(() => new Promise(() => {}));
    await click(buttons("Try again")[0]);
    expect(panel()?.textContent).toBe("Opening the draft pull request…");
  });

  it("asks the PM before opening one when trying again after an uncertain attempt finds none", async () => {
    const uncertain = record("uncertain");
    publish.mockImplementation(async (_task: string, confirm: boolean) =>
      confirm
        ? record("created", { url: PR, updated_at: "2026-12-06T10:02:00.000Z" })
        : { ...uncertain, confirm_create: true },
    );
    data.deliveries = [done({ publishable: true, publication: uncertain })];
    dialog.ask.mockResolvedValueOnce(false);
    await render();
    await click(buttons("Try again")[0]);
    expect(publish.mock.calls).toEqual([["done", false]]);
    expect(dialog.ask).toHaveBeenCalledTimes(1);
    expect(dialog.ask.mock.calls[0][0]).toBe("Sonata found no pull request for this branch. Open one now?");
    expect(panel()?.textContent).toBe(
      "Sonata can't tell whether the pull request was opened. Check on GitHub, then try again.Try again",
    );

    await click(buttons("Try again")[0]);
    expect(dialog.ask).toHaveBeenCalledTimes(2);
    expect(publish.mock.calls).toEqual([
      ["done", false],
      ["done", false],
      ["done", true],
    ]);
    expect(panel()?.textContent).toBe("Draft pull request openedView it on GitHub");
  });

  it("opens only an https link on the forge's own host, and shows any other address as plain text", async () => {
    for (const url of ["http://github.com/acme/shop/pull/7", "https://github.example.test/acme/shop/pull/7"]) {
      data.deliveries = [done({ publishable: true, publication: record("created", { url }) })];
      await render();
      expect(links(), url).toHaveLength(0);
      expect(buttons("View it on GitHub")).toHaveLength(0);
      expect(panel()?.textContent).toBe(`Draft pull request opened${url}`);
    }
    expect(dialog.openUrl).not.toHaveBeenCalled();
  });

  it("reads again when its project's publication changes", async () => {
    data.deliveries = [done({ publishable: true })];
    await render();
    data.deliveries = [done({ publishable: true, publication: record("created", { url: PR }) })];
    vi.useFakeTimers();
    await interact(async () => {
      listener({ type: "work_items_changed", project_id: "default" });
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(panel()?.textContent).toBe("Draft pull request openedView it on GitHub");
  });
});

describe("a delivery's turn on the project's branch", () => {
  const first = task("first", { title: "Fix the export button label" });
  const waiting = (extra: Partial<Extract<DeliveryNow, { kind: "waits_turn" }>> = {}) =>
    delivery("second", {
      now: { kind: "waits_turn", holder: first, waits_for: "working", ahead: 0, ...extra },
      copy: { kind: "none" },
      task: task("second", { title: "Fix the import button label", state: "pending", waiting_turn: true }),
      turn: { state: "waiting", hold: null, leftovers: null, discarding: false },
    });
  const line = () => cards()[0].querySelector(".delivery-now")?.textContent;
  const held = (
    hold: "unfinished" | "rewritten" | "moved" = "unfinished",
    leftovers: string | null = null,
    discarding = false,
  ) =>
    delivery("held", {
      task: task("held", {
        title: "Fix the print button label",
        state: "finished",
        outcome: "cancelled",
        turn_held: true,
      }),
      now: { kind: "stopped", outcome: "cancelled" },
      copy: { kind: "removed" },
      turn: { state: "held", hold, leftovers, discarding },
    });
  const HELD =
    "This delivery stopped after changing the code. Its changes are still on the project's branch, and later deliveries " +
    "wait until you choose: keep them to build on them, or discard them to take them off.";

  it("names the delivery a waiting delivery waits for, which opens its task, and how many wait before it", async () => {
    data.deliveries = [waiting({ ahead: 1 })];
    data.waiting = [data.deliveries[0].task];
    await render();
    expect(line()).toBe(
      "Waits for its turn: “Fix the export button label” is changing the code first · 1 delivery waits before it",
    );
    await click(buttons("Fix the export button label", cards()[0])[0]);
    expect(onOpen).toHaveBeenCalledWith(first);
    expect(host.querySelector(".overview-attention")?.textContent).toContain(
      "Waits for its turn: deliveries of this project add to one branch, one at a time.",
    );

    const cases: [Partial<Extract<DeliveryNow, { kind: "waits_turn" }>>, string][] = [
      [{ waits_for: "needs_you" }, "Waits for its turn: “Fix the export button label” needs you first"],
      [
        { waits_for: "keep_or_discard" },
        "Waits for its turn: keep or discard the changes of “Fix the export button label” first",
      ],
      [
        { waits_for: "tidying", ahead: 2 },
        "Waits for its turn: Sonata is tidying up after “Fix the export button label” · 2 deliveries wait before it",
      ],
      [
        { waits_for: "branch", holder: null },
        "Waits: Sonata can't use the project's branch right now. Ask whoever set up this project to look at it.",
      ],
      [{ waits_for: "queue", holder: null, ahead: 1 }, "Waits for its turn · 1 delivery waits before it"],
    ];
    for (const [now, text] of cases) {
      data.deliveries = [waiting(now)];
      await interact(async () => dispose());
      await render();
      expect(line(), now.waits_for).toBe(text);
    }
  });

  it("offers to keep or discard a held delivery's changes, and counts it in Needs you", async () => {
    data.deliveries = [held()];
    data.needs_you = [data.deliveries[0].task];
    await render();
    const card = cards()[0];
    expect(card.querySelector(".delivery-held")?.textContent).toBe(`${HELD}Keep changesDiscard changes`);
    expect(host.querySelector(".overview-summary .has-attention")?.textContent).toBe("1Needs you");
    expect(host.querySelector(".overview-attention")?.textContent).toContain(
      "Stopped after changing the code. Keep or discard its changes on the Overview; later deliveries wait until you do.",
    );
    read.mockClear();
    await click(buttons("Keep changes", card)[0]);
    expect(branchCalls.keepDeliveryChanges).toHaveBeenCalledWith("held");
    expect(dialog.ask).not.toHaveBeenCalled();
    expect(read).toHaveBeenCalled();

    branchCalls.keepDeliveryChanges.mockRejectedValueOnce({ code: "deliveryTurnNotHeld", params: {} });
    await click(buttons("Keep changes", card)[0]);
    expect(card.querySelector('.delivery-held [role="alert"]')?.textContent).toBe(
      "These changes no longer wait for you to keep or discard them.",
    );
  });

  it("says what a bot also did to held changes, and asks before keeping rewritten ones", async () => {
    data.deliveries = [held("moved")];
    await render();
    expect(cards()[0].querySelector(".delivery-held")?.textContent).toContain(
      "A bot also left the code on another branch. Sonata saved that work and put the code back on the project's branch.",
    );
    data.deliveries = [held("rewritten")];
    await interact(async () => dispose());
    await render();
    expect(cards()[0].querySelector(".delivery-held")?.textContent).toContain(
      "A bot also rewrote changes that earlier deliveries made.",
    );
    dialog.ask.mockResolvedValueOnce(false);
    await click(buttons("Keep changes")[0]);
    expect(dialog.ask.mock.calls[0][0]).toBe(
      "Keep the changes of “Fix the print button label”? They rewrote changes of earlier deliveries, " +
        "so Sonata may not be able to update the pull request.",
    );
    expect(branchCalls.keepDeliveryChanges).not.toHaveBeenCalled();
    await click(buttons("Keep changes")[0]);
    expect(branchCalls.keepDeliveryChanges).toHaveBeenCalledWith("held");
  });

  it("says a held delivery also left work Sonata saved aside, which Keep doesn't keep, and names its ref only under Details", async () => {
    const LEFTOVERS =
      "This delivery also left unfinished work that isn't on the project's branch. Sonata saved it aside: if you keep " +
      "the changes, only what the delivery committed stays on the branch. Whoever set up this project can get the saved work back.";
    const REF = "refs/sonata/leftovers/held";
    data.deliveries = [held("unfinished", REF)];
    await render();
    const box = cards()[0].querySelector<HTMLElement>(".delivery-held")!;
    expect([...box.querySelectorAll(":scope > p")].map((p) => p.textContent)).toEqual([HELD, LEFTOVERS]);
    const details = box.querySelector("details")!;
    expect(details.open).toBe(false);
    expect(details.textContent).toBe(`DetailsSaved work: ${REF}`);
    expect(details.querySelector("code")?.textContent).toBe(REF);
    expect([...box.querySelectorAll(":scope > p")].some((p) => p.textContent?.includes("refs/"))).toBe(false);
    // Information only: Keep asks nothing more and keeps as before.
    await click(buttons("Keep changes", box)[0]);
    expect(dialog.ask).not.toHaveBeenCalled();
    expect(branchCalls.keepDeliveryChanges).toHaveBeenCalledWith("held");

    // Nothing saved aside: nothing said of it.
    data.deliveries = [held()];
    await interact(async () => dispose());
    await render();
    expect(cards()[0].querySelector(".delivery-held")?.textContent).not.toContain("unfinished work");
    expect(cards()[0].querySelector(".delivery-held details")).toBeNull();

    // A bot that left the code on another branch: its line already says Sonata saved that work; the ref is under Details.
    data.deliveries = [held("moved", REF)];
    await interact(async () => dispose());
    await render();
    const moved = cards()[0].querySelector<HTMLElement>(".delivery-held")!;
    expect(moved.textContent).toContain("Sonata saved that work and put the code back on the project's branch.");
    expect(moved.textContent).not.toContain(LEFTOVERS);
    expect(moved.querySelector("details code")?.textContent).toBe(REF);
  });

  it("asks before discarding a held delivery's changes", async () => {
    data.deliveries = [held()];
    dialog.ask.mockResolvedValueOnce(false);
    await render();
    await click(buttons("Discard changes")[0]);
    expect(dialog.ask).toHaveBeenCalledTimes(1);
    expect(dialog.ask.mock.calls[0][0]).toBe(
      "Discard the changes of “Fix the print button label”? Sonata takes them off the project's branch, " +
        "and the next delivery starts without them. Whoever set up the project can still get them back.",
    );
    expect(dialog.ask.mock.calls[0][1]).toMatchObject({
      title: "Discard changes",
      okLabel: "Discard changes",
      kind: "warning",
    });
    expect(branchCalls.discardDeliveryChanges).not.toHaveBeenCalled();
    await click(buttons("Discard changes")[0]);
    expect(branchCalls.discardDeliveryChanges).toHaveBeenCalledWith("held");
  });

  it("says a Discard that did not finish keeps later deliveries waiting, and offers Discard alone", async () => {
    const DISCARDING =
      "Sonata began to discard this delivery's changes and didn't finish, so later deliveries wait. Discard them " +
      "again to finish. If that fails too, ask whoever set up this project to look at it.";
    const REF = "refs/sonata/leftovers/held";
    data.deliveries = [held("rewritten", REF)];
    branchCalls.discardDeliveryChanges.mockRejectedValueOnce({
      code: "deliveryDiscardFailed",
      params: { error: "fatal: cannot reset" },
    });
    await render();
    const box = () => cards()[0].querySelector<HTMLElement>(".delivery-held")!;
    await click(buttons("Discard changes", box())[0]);
    // The engine kept the changes held, and the card reads them again.
    data.deliveries = [held("rewritten", REF, true)];
    vi.useFakeTimers();
    await interact(async () => {
      listener({ type: "work_items_changed", project_id: "default" });
      await vi.advanceTimersByTimeAsync(300);
    });
    expect([...box().querySelectorAll(":scope > p.warning-text")].map((p) => p.textContent)).toEqual([DISCARDING]);
    expect(box().querySelector('[role="alert"]')?.textContent).toBe(
      "Sonata could not discard this delivery's changes: fatal: cannot reset",
    );
    expect(buttons("Keep changes", box())).toHaveLength(0);
    expect(buttons("Discard changes", box())).toHaveLength(1);
    expect(box().querySelector("details code")?.textContent).toBe(REF);
  });

  it("says what the PM chose, and when Sonata hands the branch on or can't", async () => {
    data.deliveries = [
      delivery("kept", {
        now: { kind: "stopped", outcome: "failed" },
        copy: { kind: "removed" },
        turn: { state: "kept", hold: "unfinished", leftovers: null, discarding: false },
      }),
      delivery("discarded", {
        now: { kind: "stopped", outcome: "failed" },
        copy: { kind: "removed" },
        turn: { state: "discarded", hold: "unfinished", leftovers: null, discarding: false },
      }),
      delivery("handing", {
        now: { kind: "done", verified: null },
        copy: { kind: "handing_on" },
        turn: { state: "holding", hold: null, leftovers: null, discarding: false },
      }),
      delivery("stuck", {
        now: { kind: "done", verified: null },
        turn: { state: "holding", hold: null, leftovers: null, discarding: false },
        copy: {
          kind: "hand_on_failed",
          error: "the branch's folder holds work that Sonata can't save: module",
          path: "/data/branch-1",
        },
      }),
    ];
    await render();
    const [kept, discarded, handing, stuck] = cards();
    expect(kept.querySelector(".delivery-copy")?.textContent).toBe("You kept its changes.");
    expect(discarded.querySelector(".delivery-copy")?.textContent).toBe("You discarded its changes.");
    for (const card of [kept, discarded]) expect(buttons("Keep changes", card)).toHaveLength(0);
    expect(handing.querySelector(".delivery-copy")?.textContent).toBe("Tidying up the code for the next delivery");
    expect(stuck.querySelector(".delivery-copy")?.textContent).toBe(
      "Sonata couldn't tidy up the code after this delivery, so later " +
        "deliveries wait. It will try again later. Ask whoever set up this project to look at it.",
    );
    expect(stuck.querySelector("details")?.textContent).toBe(
      "Detailsthe branch's folder holds work that Sonata can't save: moduleFolder: /data/branch-1",
    );
    expect(stuck.querySelector("details code")?.textContent).toBe("/data/branch-1");
  });
});

describe("the project's branch", () => {
  const PR = "https://github.com/acme/shop/pull/9";
  const record = (state: BranchPublication["state"], extra: Partial<BranchPublication> = {}): BranchPublication => ({
    branch_id: "b1",
    project_id: "default",
    forge: "github",
    repository: "github.com/acme/shop",
    remote: "origin",
    remote_url: "git@github.com:acme/shop.git",
    branch: "sonata/shop-1",
    target: "main",
    number: "9",
    opened: true,
    head_sha: "a".repeat(40),
    head_turn: "first",
    title: "Shop: changes from Sonata",
    body_sha256: null,
    state,
    url: PR,
    error: null,
    behind: false,
    created_at: "2026-12-06T10:00:00.000Z",
    updated_at: "2026-12-06T10:00:00.000Z",
    unpublished: 0,
    ...extra,
  });
  const branch = (extra: Partial<ProjectBranchView> = {}): ProjectBranchView => ({
    id: "b1",
    branch: "sonata/shop-1",
    base_branch: "main",
    path: "/data/deliveries/default/branch-b1",
    status: "ready",
    problem: null,
    deliveries: 2,
    working: null,
    busy: false,
    publishable: true,
    publication: null,
    ...extra,
  });
  const panel = () => host.querySelector<HTMLElement>(".overview-branch");
  const publication = () => panel()?.querySelector<HTMLElement>(".delivery-publication");
  const UNPUBLISHED =
    "Start a new branch from main? The next delivery starts from main as it is then. This branch and its pull request stay as they are.";

  it("shows nothing for a project that never had a branch", async () => {
    await render();
    expect(panel()).toBeNull();
  });

  it("offers to open the branch's pull request, and to update it with the count of new deliveries", async () => {
    data.branch = branch();
    await render();
    expect(panel()?.querySelector("h2")?.textContent).toBe("The project's branch");
    expect(panel()?.textContent).toContain(
      "Each finished delivery adds its changes here, one after another. Your own folder stays as you left it.",
    );
    expect(panel()?.textContent).toContain("2 finished deliveries on it");
    await click(buttons("Open a draft pull request", panel()!)[0]);
    expect(branchCalls.publishProjectBranch).toHaveBeenCalledWith("b1", false);

    let answer!: (value: BranchPublication) => void;
    branchCalls.publishProjectBranch.mockReset().mockImplementation(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    data.branch = branch({ deliveries: 3, publication: record("created", { unpublished: 2 }) });
    await interact(async () => dispose());
    await render();
    expect(publication()?.textContent).toBe(
      "Draft pull request opened2 finished deliveries aren't in the pull request yet.View it on GitHubUpdate pull request (2 new deliveries)",
    );
    await click(buttons("Update pull request (2 new deliveries)")[0]);
    expect(branchCalls.publishProjectBranch).toHaveBeenCalledWith("b1", false);
    expect(buttons("Updating the pull request…")[0].disabled).toBe(true);
    await interact(async () => answer(record("updated", { updated_at: "2026-12-06T10:05:00.000Z" })));
    expect(publication()?.textContent).toBe(
      "Pull request updatedEvery finished delivery is in the pull request.View it on GitHub",
    );
    expect(buttons("Update pull request (2 new deliveries)")).toHaveLength(0);
  });

  it("offers to update a pull request that lacks the newest reviewed commit, and says while an update runs", async () => {
    data.branch = branch({ publication: record("found", { behind: true }) });
    await render();
    expect(buttons("Update pull request (1 new delivery)", panel()!)).toHaveLength(1);
    for (const state of ["editing", "pushing"] as const) {
      data.branch = branch({ publication: record(state) });
      await interact(async () => dispose());
      await render();
      expect(publication()?.textContent, state).toBe("Updating the pull request…");
    }
  });

  it("disables Start a new branch while a delivery works or is held, and warns of finished deliveries not in the pull request", async () => {
    data.branch = branch({ busy: true });
    await render();
    expect(buttons("Start a new branch")[0].disabled).toBe(true);

    data.branch = branch({ publication: record("created", { unpublished: 2 }) });
    await interact(async () => dispose());
    await render();
    dialog.ask.mockResolvedValueOnce(false);
    await click(buttons("Start a new branch")[0]);
    expect(dialog.ask.mock.calls[0][0]).toBe(
      `${UNPUBLISHED} 2 finished deliveries on this branch aren't in its pull request yet.`,
    );
    expect(dialog.ask.mock.calls[0][1]).toMatchObject({
      title: "Start a new branch",
      okLabel: "Start a new branch",
      kind: "warning",
    });
    expect(branchCalls.startNewProjectBranch).not.toHaveBeenCalled();

    // With no pull request yet, every finished delivery on it is missing from one.
    data.branch = branch({ deliveries: 1 });
    await interact(async () => dispose());
    await render();
    read.mockClear();
    await click(buttons("Start a new branch")[0]);
    expect(dialog.ask.mock.calls[1][0]).toBe(
      `${UNPUBLISHED} 1 finished delivery on this branch isn't in its pull request yet.`,
    );
    expect(branchCalls.startNewProjectBranch).toHaveBeenCalledWith("b1");
    expect(read).toHaveBeenCalled();

    data.branch = branch({ publication: record("updated") });
    branchCalls.startNewProjectBranch.mockRejectedValueOnce({
      code: "projectBranchBusy",
      params: { task: "Fix the export" },
    });
    await interact(async () => dispose());
    await render();
    await click(buttons("Start a new branch")[0]);
    expect(dialog.ask.mock.calls[2][0]).toBe(UNPUBLISHED);
    expect(panel()?.querySelector('[role="alert"]')?.textContent).toBe(
      "Sonata can't start a new branch while “Fix the export” is working on this one. Try again when it's done.",
    );
  });

  it("says to start a new branch once the pull request was merged, and to reopen or start one once it was closed", async () => {
    data.branch = branch({ publication: record("merged", { unpublished: 1 }) });
    await render();
    expect(publication()?.textContent).toBe(
      "The pull request was merged. Start a new branch for the next deliveries.View it on GitHub",
    );
    expect(buttons("Start a new branch")[0].disabled).toBe(false);
    data.branch = branch({ publication: record("closed") });
    await interact(async () => dispose());
    await render();
    expect(publication()?.textContent).toBe(
      "The pull request was closed. Reopen it on GitHub, or start a new branch.View it on GitHubTry again",
    );
  });

  it("keeps the branch's name and folder, and Sonata's own error, under Details", async () => {
    data.branch = branch({ deliveries: 0, problem: "the branch's folder is gone", publishable: false });
    await render();
    expect(panel()?.textContent).toContain("No finished delivery on it yet.");
    expect(panel()?.querySelector(".warning-text")?.textContent).toBe(
      "Sonata can't use this branch right now and will try again later. Ask whoever set up this project to look at it.",
    );
    expect(panel()?.querySelector("details")?.textContent).toBe(
      "Detailsthe branch's folder is goneBranch: sonata/shop-1Folder: /data/deliveries/default/branch-b1",
    );
    expect([...panel()!.querySelectorAll("details code")].map((code) => code.textContent)).toEqual([
      "sonata/shop-1",
      "/data/deliveries/default/branch-b1",
    ]);
    expect(panel()?.querySelector(":scope > p:not(.muted):not(.warning-text)")?.textContent).not.toContain(
      "sonata/shop-1",
    );
  });

  it("counts only finished deliveries on the branch, and names the delivery that works on it now", async () => {
    data.branch = branch({
      deliveries: 0,
      working: "Add the total below the price list",
      busy: true,
      publishable: false,
    });
    await render();
    const lines = () => [...panel()!.querySelectorAll(":scope > p")].map((p) => p.textContent);
    expect(lines()).toContain("No finished delivery on it yet.");
    expect(panel()?.querySelector(".overview-branch-working")?.textContent).toBe(
      "“Add the total below the price list” is working on it now.",
    );
    expect(panel()?.textContent).not.toContain("changed the code");

    data.branch = branch({ deliveries: 1, working: "Add the free shipping note", busy: true });
    await interact(async () => dispose());
    await render();
    expect(lines()).toContain("1 finished delivery on it");
    expect(panel()?.querySelector(".overview-branch-working")?.textContent).toBe(
      "“Add the free shipping note” is working on it now.",
    );

    data.branch = branch({ deliveries: 1, working: null, busy: true });
    await interact(async () => dispose());
    await render();
    expect(panel()?.querySelector(".overview-branch-working")).toBeNull();

    await interact(async () => {
      await i18n.changeLanguage("de");
    });
    data.branch = branch({ deliveries: 0, working: "Summe anzeigen" });
    await interact(async () => dispose());
    await render();
    expect(lines()).toContain("Noch keine fertige Lieferung darauf.");
    expect(panel()?.querySelector(".overview-branch-working")?.textContent).toBe(
      "„Summe anzeigen“ arbeitet gerade daran.",
    );
  });

  it("lists every earlier branch that holds finished deliveries, with its pull request when it has one, and its name under Details", async () => {
    const PR3 = "https://github.com/acme/shop/pull/3";
    data.earlier_branches = [
      { id: "b2", branch: "sonata/shop-2", retired_at: "2026-12-02T10:00:00.000Z", deliveries: 2, publication: null },
      {
        id: "b1",
        branch: "sonata/shop-1",
        retired_at: "2026-12-01T10:00:00.000Z",
        deliveries: 1,
        publication: record("failed", {
          branch_id: "b1",
          url: null,
          number: null,
          error: { code: "publicationBranchUnreviewed", params: {} },
        }),
      },
      {
        id: "b0",
        branch: "sonata/shop",
        retired_at: null,
        deliveries: 3,
        publication: record("created", { branch_id: "b0", url: PR3 }),
      },
    ];
    await render();
    const earlier = panel()!.querySelector<HTMLDetailsElement>("details.overview-branch-earlier")!;
    expect(earlier.open).toBe(false);
    const items = [...earlier.querySelectorAll<HTMLElement>(".overview-branch-left")];
    expect(items.map((item) => item.querySelector(":scope > p:not(.overview-branch-left-when)")?.textContent)).toEqual([
      "2 finished deliveries on it",
      "1 finished delivery on it",
      "3 finished deliveries on it",
    ]);
    expect(items.map((item) => item.querySelectorAll("a").length)).toEqual([0, 0, 1]);
    const link = items[2].querySelector("a")!;
    expect(link.textContent).toBe("View it on GitHub");
    await click(link);
    expect(dialog.openUrl).toHaveBeenCalledWith(PR3);
    for (const [at, name] of ["sonata/shop-2", "sonata/shop-1", "sonata/shop"].entries()) {
      const details = items[at].querySelector("details")!;
      expect(details.open, name).toBe(false);
      expect(details.textContent).toBe(`DetailsBranch: ${name}`);
      expect(details.querySelector("code")?.textContent).toBe(name);
      expect(
        [...items[at].querySelectorAll(":scope > p")].some((p) => p.textContent?.includes(name)),
        name,
      ).toBe(false);
    }
  });

  it("dates each earlier branch by when it was put away, in the UI's language, and gives no date while it is still put away", async () => {
    const at = { b2: "2026-12-02T10:00:00.000Z", b1: "2026-11-20T15:30:00.000Z" };
    data.earlier_branches = [
      { id: "b2", branch: "sonata/shop-2", retired_at: at.b2, deliveries: 2, publication: null },
      { id: "b1", branch: "sonata/shop-1", retired_at: at.b1, deliveries: 2, publication: null },
      { id: "b0", branch: "sonata/shop", retired_at: null, deliveries: 3, publication: null },
    ];
    const rows = () => [...panel()!.querySelectorAll<HTMLElement>(".overview-branch-left")];
    // The date, then the count: the first line of a row says which branch it is, without its name.
    const firstLines = () => rows().map((row) => row.querySelector(":scope > p")?.textContent);
    const dated = (iso: string, language: string) =>
      new Date(iso).toLocaleString(language, { dateStyle: "medium", timeStyle: "short" });
    await render();
    expect(firstLines()).toEqual([
      `Put away on ${dated(at.b2, "en")}`,
      `Put away on ${dated(at.b1, "en")}`,
      "3 finished deliveries on it",
    ]);
    expect(firstLines()[0]).toMatch(/^Put away on (Dec|Nov) \d{1,2}, 2026, \d{1,2}:\d{2}\s[AP]M$/);
    expect(firstLines()[0]).not.toBe(firstLines()[1]);
    expect(rows().map((row) => row.querySelectorAll(".overview-branch-left-when").length)).toEqual([1, 1, 0]);
    expect(rows().map((row) => [...row.querySelectorAll(":scope > p")].map((p) => p.textContent))[1]).toEqual([
      `Put away on ${dated(at.b1, "en")}`,
      "2 finished deliveries on it",
    ]);

    for (const [language, word] of [
      ["es", "Guardada el"],
      ["de", "Beiseitegelegt am"],
      ["fr", "Rangée le"],
    ] as const) {
      await interact(async () => {
        await i18n.changeLanguage(language);
      });
      await interact(async () => dispose());
      await render();
      expect(firstLines()[0], language).toBe(`${word} ${dated(at.b2, language)}`);
      expect(rows()[2].querySelector(".overview-branch-left-when"), language).toBeNull();
    }
    expect(firstLines()[0]).toMatch(/^Rangée le \d{1,2} (nov\.|déc\.) 2026/);
  });

  it("never says the pull request is updated or has every delivery beside Update pull request, nor offers Update when it lacks none", async () => {
    const UPDATED = "Pull request updated",
      UP = "Every finished delivery is in the pull request.",
      SAME = "Nothing to update";
    const states: BranchPublication["state"][] = [
      "pushing",
      "creating",
      "created",
      "found",
      "editing",
      "updated",
      "uncertain",
      "failed",
      "closed",
      "merged",
    ];
    for (const state of states)
      for (const unpublished of [0, 1, 2])
        for (const behind of [false, true])
          for (const publishable of [true, false]) {
            const label = `${state}, ${unpublished} unpublished, behind ${behind}, publishable ${publishable}`;
            const error = state === "failed" ? { code: "publicationBranchMoved", params: {} } : null;
            data.branch = branch({ publishable, publication: record(state, { unpublished, behind, error }) });
            await interact(async () => dispose());
            await render();
            const text = publication()?.textContent ?? "";
            const update = [...(publication()?.querySelectorAll("button") ?? [])].filter((b) =>
              b.textContent?.startsWith("Update pull request"),
            );
            const open = state === "created" || state === "found" || state === "updated";
            const lacks = open ? Math.max(unpublished, behind ? 1 : 0) : 0;
            if (update.length > 0 || lacks > 0) {
              for (const claim of [UPDATED, UP, SAME]) expect(text, `${label}: ${claim}`).not.toContain(claim);
            }
            if (open && lacks === 0) {
              expect(update, label).toHaveLength(0);
              expect(text, label).toContain(UP);
            }
            if (open && lacks > 0)
              expect(
                update.map((b) => b.textContent),
                label,
              ).toEqual(
                publishable ? [`Update pull request (${lacks} new ${lacks === 1 ? "delivery" : "deliveries"})`] : [],
              );
            if (open && unpublished > 0)
              expect(text, label).toContain(
                unpublished === 1
                  ? "1 finished delivery isn't in the pull request yet."
                  : "2 finished deliveries aren't in the pull request yet.",
              );
            if (!open) expect(update, label).toHaveLength(0);
          }
  });

  it("says a click with nothing new changed nothing, until a delivery finishes that the pull request lacks", async () => {
    const at = "2026-12-06T10:05:00.000Z";
    branchCalls.publishProjectBranch.mockResolvedValue(record("found", { updated_at: at, unchanged: true }));
    data.branch = branch({
      publication: record("failed", { error: { code: "publicationUpdateFailed", params: { error: "timed out" } } }),
    });
    await render();
    await click(buttons("Try again", panel()!)[0]);
    const SAME = "Nothing to update: every finished delivery is already in the pull request.";
    expect(publication()?.textContent).toBe(`${SAME}View it on GitHub`);
    expect(publication()?.querySelectorAll("button")).toHaveLength(0);

    // The Overview reads the same record again, without the click's word: the panel still says what the click found.
    vi.useFakeTimers();
    const refresh = () =>
      interact(async () => {
        listener({ type: "work_items_changed", project_id: "default" });
        await vi.advanceTimersByTimeAsync(300);
      });
    data.branch = branch({ publication: record("found", { updated_at: at }) });
    await refresh();
    expect(publication()?.textContent).toBe(`${SAME}View it on GitHub`);

    // A delivery finished that the pull request lacks: Update pull request, and no word that nothing is new.
    data.branch = branch({ deliveries: 3, publication: record("found", { updated_at: at, unpublished: 1 }) });
    await refresh();
    expect(publication()?.textContent).toBe(
      "A pull request was already open1 finished delivery isn't in the pull request yet." +
        "View it on GitHubUpdate pull request (1 new delivery)",
    );
  });

  it('drops "Pull request updated" once a newer delivery waits for the pull request', async () => {
    data.branch = branch({ deliveries: 3, publication: record("updated", { unpublished: 1 }) });
    await render();
    expect(publication()?.textContent).toBe(
      "1 finished delivery isn't in the pull request yet.View it on GitHubUpdate pull request (1 new delivery)",
    );
    data.branch = branch({ deliveries: 3, publication: record("updated") });
    await interact(async () => dispose());
    await render();
    expect(publication()?.textContent).toBe(
      "Pull request updatedEvery finished delivery is in the pull request.View it on GitHub",
    );
  });

  it("says Sonata puts the old branch away, and lists earlier branches with their pull requests", async () => {
    data.branch = branch({ status: "retiring", publishable: false, publication: record("merged") });
    data.earlier_branches = [
      {
        id: "b0",
        branch: "sonata/shop",
        retired_at: "2026-12-01T10:00:00.000Z",
        deliveries: 3,
        publication: record("merged", { branch_id: "b0", url: "https://github.com/acme/shop/pull/3" }),
      },
    ];
    await render();
    expect(panel()?.textContent).toContain(
      "Sonata is putting the old branch away. The next delivery starts a new one.",
    );
    expect(buttons("Start a new branch")).toHaveLength(0);
    const earlier = panel()!.querySelector<HTMLDetailsElement>("details.overview-branch-earlier")!;
    expect(earlier.open).toBe(false);
    expect(earlier.querySelector("summary")?.textContent).toBe("Earlier branches");
    const link = earlier.querySelector("a")!;
    expect(link.textContent).toBe("View it on GitHub");
    await click(link);
    expect(dialog.openUrl).toHaveBeenCalledWith("https://github.com/acme/shop/pull/3");

    data.branch = null;
    await interact(async () => dispose());
    await render();
    expect(panel()?.querySelector("details.overview-branch-earlier")).not.toBeNull();
  });
});

describe("the project's lessons", () => {
  const lesson = (id: string, extra: Partial<Lesson> = {}): Lesson => ({
    id,
    project_id: "default",
    text: `Lesson ${id}.`,
    author: "dev-reviewer",
    state: "kept",
    edited: false,
    work_item_id: "fix",
    run_id: "r-fix",
    step_id: "review",
    round: 2,
    result_message: "m-review",
    created_at: "2026-12-06T10:00:00.000Z",
    decided_at: "2026-12-06T11:00:00.000Z",
    sent: true,
    ...extra,
  });
  const section = () => host.querySelector<HTMLElement>(".overview-lessons")!;
  const rows = () => [...section().querySelectorAll<HTMLElement>(".lesson")];
  const names = (row: HTMLElement) => [...row.querySelectorAll("button")].map((b) => b.textContent?.trim());
  const caption = (row: HTMLElement) => row.querySelector("figcaption")?.textContent;
  const quoted = (row: HTMLElement) => row.querySelector("blockquote")?.textContent;
  const type = (input: HTMLInputElement, text: string) =>
    interact(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });

  it("lists each lesson under who wrote it, a bot's quoted as its words, and marks the kept ones not sent", async () => {
    lessons = [
      lesson("new", { state: "proposed", decided_at: null, sent: false, text: "Format money with formatCents." }),
      lesson("mine", { author: "user", work_item_id: null, text: "The price page is also at /legacy." }),
      lesson("old", { sent: false }),
      lesson("gone", { state: "retired" }),
      lesson("no", { state: "discarded", author: "" }),
    ];
    await render();
    expect(section().querySelector("h2")?.textContent).toBe("Lessons");
    expect(section().textContent).toContain(
      "Short notes for the bots of later deliveries. Only the ones you keep are sent.",
    );
    const [proposed, mine, old, retired, discarded] = rows();
    expect([caption(proposed), quoted(proposed)]).toEqual([
      "Suggested by @dev-reviewer",
      "Format money with formatCents.",
    ]);
    expect([caption(mine), quoted(mine)]).toEqual(["Written by you", "The price page is also at /legacy."]);
    expect(caption(discarded)).toBe("Suggested by a bot");
    expect(old.textContent).toContain("Not sent: only the 10 newest go to the bots");
    expect(mine.textContent).not.toContain("Not sent");
    expect(retired.textContent).toContain("Retired");
    expect(discarded.textContent).toContain("Discarded");
    expect(rows().map(names)).toEqual([
      ["Keep", "Discard", "Edit", "Delete"],
      ["Edit", "Retire", "Delete"],
      ["Edit", "Retire", "Delete"],
      ["Keep", "Edit", "Delete"],
      ["Keep", "Delete"],
    ]);
  });

  it("keeps, discards, retires and deletes a lesson, and shows the list the engine answers each time", async () => {
    lessons = [lesson("a", { state: "proposed", sent: false }), lesson("b")];
    await render();
    lessonCalls.keepLesson.mockResolvedValueOnce([lesson("a"), lesson("b", { sent: false })]);
    await click(buttons("Keep", rows()[0])[0]);
    expect(lessonCalls.keepLesson).toHaveBeenCalledWith("a");
    expect(rows()[1].textContent).toContain("Not sent");

    lessonCalls.retireLesson.mockResolvedValueOnce([lesson("a"), lesson("b", { state: "retired", sent: false })]);
    await click(buttons("Retire", rows()[1])[0]);
    expect(lessonCalls.retireLesson).toHaveBeenCalledWith("b");
    expect(rows()[1].textContent).toContain("Retired");

    lessonCalls.discardLesson.mockResolvedValueOnce([
      lesson("a", { state: "discarded" }),
      lesson("b", { state: "retired" }),
    ]);
    lessons = [lesson("a", { state: "proposed" })];
    await interact(async () => dispose());
    await render();
    await click(buttons("Discard", rows()[0])[0]);
    expect(lessonCalls.discardLesson).toHaveBeenCalledWith("a");
    expect(rows()[0].textContent).toContain("Discarded");

    dialog.ask.mockResolvedValueOnce(false);
    await click(buttons("Delete", rows()[0])[0]);
    expect(dialog.ask.mock.calls[0][0]).toBe("Delete this lesson? This can't be undone.");
    expect(lessonCalls.deleteLesson).not.toHaveBeenCalled();
    lessonCalls.deleteLesson.mockResolvedValueOnce([lesson("b", { state: "retired" })]);
    await click(buttons("Delete", rows()[0])[0]);
    expect(lessonCalls.deleteLesson).toHaveBeenCalledWith("a");
    expect(rows()).toHaveLength(1);
  });

  it("edits a bot's lesson, which then reads as written by the user, and says why the engine refused an edit", async () => {
    lessons = [lesson("a", { state: "proposed", text: "Use formatCents." })];
    await render();
    await click(buttons("Edit", rows()[0])[0]);
    const input = rows()[0].querySelector<HTMLInputElement>("input")!;
    expect(input.value).toBe("Use formatCents.");
    expect(input.getAttribute("aria-label")).toBe("Lesson");
    lessonCalls.editLesson.mockRejectedValueOnce({ code: "lessonTooLong", params: { max: "200" } });
    await type(input, "x".repeat(201));
    await click(buttons("Save", rows()[0])[0]);
    expect(rows()[0].querySelector('[role="alert"]')?.textContent).toBe(
      "Keep the lesson to one line of 200 characters at most.",
    );

    lessonCalls.editLesson.mockResolvedValueOnce([
      lesson("a", { state: "proposed", author: "user", edited: true, text: "Format money with formatCents." }),
    ]);
    await type(rows()[0].querySelector<HTMLInputElement>("input")!, "Format money with formatCents.");
    await click(buttons("Save", rows()[0])[0]);
    expect(lessonCalls.editLesson).toHaveBeenLastCalledWith("a", "Format money with formatCents.");
    expect(rows()[0].querySelector("input")).toBeNull();
    expect([caption(rows()[0]), quoted(rows()[0])]).toEqual(["Written by you", "Format money with formatCents."]);
    expect(section().textContent).not.toContain("Suggested by");

    await click(buttons("Edit", rows()[0])[0]);
    await click(buttons("Cancel", rows()[0])[0]);
    expect(rows()[0].querySelector("input")).toBeNull();
  });

  it("adds a lesson the user writes, and says when there is none yet", async () => {
    await render();
    expect(section().textContent).toContain(
      "No lessons yet. A reviewer suggests one when a change it asked for taught something.",
    );
    const add = buttons("Add a lesson", section())[0];
    expect(add.disabled).toBe(true);
    const input = section().querySelector<HTMLInputElement>('input[aria-label="New lesson"]')!;
    await type(input, "Write dates as 6 December 2026.");
    lessonCalls.addLesson.mockResolvedValueOnce([
      lesson("mine", { author: "user", work_item_id: null, text: "Write dates as 6 December 2026." }),
    ]);
    await click(buttons("Add a lesson", section())[0]);
    expect(lessonCalls.addLesson).toHaveBeenCalledWith("Write dates as 6 December 2026.");
    expect([caption(rows()[0]), quoted(rows()[0])]).toEqual(["Written by you", "Write dates as 6 December 2026."]);
    expect(input.value).toBe("");
  });

  it("shows a delivery's suggested lessons on its card, quoted under the bot's handle, to keep or discard there", async () => {
    const suggested = lesson("s", { state: "proposed", sent: false, text: "Buttons use the shared Button component." });
    lessons = [suggested];
    data.deliveries = [delivery("fix", { lessons: [suggested] }), delivery("other")];
    await render();
    const [fix, other] = cards();
    const block = fix.querySelector<HTMLElement>(".delivery-lessons")!;
    expect(caption(block)).toBe("Suggested by @dev-reviewer");
    expect(quoted(block)).toBe("Buttons use the shared Button component.");
    expect(names(block)).toEqual(["Keep", "Discard"]);
    expect(other.querySelector(".delivery-lessons")).toBeNull();
    lessonCalls.keepLesson.mockResolvedValueOnce([lesson("s")]);
    await click(buttons("Keep", block)[0]);
    expect(lessonCalls.keepLesson).toHaveBeenCalledWith("s");
    expect(cards()[0].querySelector(".delivery-lessons"), "kept, it leaves the card").toBeNull();
    expect(names(rows()[0])).toEqual(["Edit", "Retire", "Delete"]);
  });

  it("reads the lessons and the overview again when its project's lessons change, and not for another project", async () => {
    vi.useFakeTimers();
    await render();
    expect([lessonCalls.lessons.mock.calls.length, read.mock.calls.length]).toEqual([1, 1]);
    lessons = [lesson("new", { state: "proposed" })];
    await interact(async () => {
      listener({ type: "lessons_changed", project_id: "other" });
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect([lessonCalls.lessons.mock.calls.length, read.mock.calls.length]).toEqual([1, 1]);
    await interact(async () => {
      listener({ type: "lessons_changed", project_id: "default" });
      await vi.advanceTimersByTimeAsync(300);
    });
    expect([lessonCalls.lessons.mock.calls.length, read.mock.calls.length]).toEqual([2, 2]);
    expect(caption(rows()[0])).toBe("Suggested by @dev-reviewer");
  });
});

describe("the problems bots reported", () => {
  /** A report as the engine lists it: with its task and the tasks above it, unless `extra` gives them. */
  const report = (id: string, extra: Partial<ProblemReport> = {}): ProblemReport => {
    const made: ProblemReport = {
      id,
      project_id: "default",
      text: `Problem ${id}.`,
      bot_id: "b-writer",
      handle: "dev-writer",
      session_id: "s-fix",
      work_item_id: "fix",
      run_id: "r-fix",
      step_id: "change",
      visit_id: "v1",
      work_items: [],
      count: 1,
      first_at: "2026-12-09T10:00:00.000Z",
      last_at: "2026-12-09T10:00:00.000Z",
      ...extra,
    };
    return { ...made, work_items: extra.work_items ?? above(made.work_item_id) };
  };
  /** Dev: Feature with the step the reports name, as the project's workflows give it. */
  const feature = (): Workflow[] =>
    routes.map((w) =>
      w.name !== "Dev: Feature"
        ? w
        : {
            ...w,
            def: {
              ...w.def,
              steps: [
                { id: "change", name: "Make the change", bot_id: "b-writer", instructions: "", arrows: [], pos: null },
              ],
            },
          },
    );
  const section = () => host.querySelector<HTMLElement>(".overview-problems");
  const rows = () => [...section()!.querySelectorAll<HTMLElement>(".problem")];
  const dated = (iso: string) => new Date(iso).toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });
  const asked = () => problemCalls.problems.mock.calls.map(([taskId]) => taskId ?? "all");

  it("shows nothing while no bot reported a problem, and reads no delivery's reports", async () => {
    data.deliveries = [delivery("fix")];
    await render();
    expect(section()).toBeNull();
    expect(cards()[0].querySelector(".delivery-problem")).toBeNull();
    expect(asked()).toEqual(["all"]);
  });

  it("reads the reports in one call however many deliveries there are, and gives each delivery its own and its parts'", async () => {
    reports = [
      report("part", { handle: "dev-reviewer", work_item_id: "note", run_id: "r-note", text: "No calendar access." }),
      report("own", { text: "No node." }),
      report("chat", { work_item_id: null, run_id: null, step_id: null, text: "No network." }),
    ];
    data.deliveries = [large("large", null), delivery("fix"), delivery("docs"), delivery("tests")];
    await render();
    expect(asked()).toEqual(["all"]);
    const quoted = () => cards().map((card) => card.querySelector(".delivery-problem q")?.textContent ?? null);
    expect(quoted()).toEqual(["No calendar access.", "No node.", null, null]);
    expect(rows().map((row) => row.querySelector(".link-button")?.textContent ?? null)).toEqual([
      "Delivery large",
      "Delivery fix",
      null,
    ]);
    reports = [report("docs", { work_item_id: "docs", run_id: "r-docs", text: "No spell checker." }), ...reports];
    await interact(async () => {
      listener({ type: "problems_changed", project_id: "default" });
    });
    expect(asked()).toEqual(["all", "all"]);
    expect(quoted()).toEqual(["No calendar access.", "No node.", "No spell checker.", null]);
  });

  it("lists each report, the last reported first, quoted as its bot's words, with how often and when, and where it came from", async () => {
    const markup = "pnpm is not installed in the copy.\n**Fix:** <b>install</b> it, then [retry](https://example.com).";
    reports = [
      report("tool", { text: markup, count: 3, last_at: "2026-12-09T12:34:00.000Z" }),
      report("part", { handle: "dev-reviewer", work_item_id: "note", run_id: "r-note", step_id: "review" }),
      report("chat", {
        handle: "",
        work_item_id: null,
        run_id: null,
        step_id: null,
        text: "The sandbox has no network.",
      }),
    ];
    workflows = feature();
    data.deliveries = [delivery("fix", { steps: steps(3) }), large("large", null)];
    await render();
    expect(section()!.querySelector("h2")?.textContent).toBe("Problems bots reported");
    expect(section()!.textContent).toContain("What bots found broken while they worked");
    const [tool, part, chat] = rows();
    expect(tool.querySelector("figcaption")?.textContent).toBe("@dev-writer reported");
    // The bot's words as it wrote them: plain text, never markdown, HTML or a link.
    expect(tool.querySelector("blockquote")?.textContent).toBe(markup);
    expect(tool.querySelector("blockquote")?.querySelector("strong, b, a")).toBeNull();
    expect(tool.querySelector(".problem-meta")?.textContent).toBe(
      `In Delivery fix · Make the change · Reported 3 times, last on ${dated("2026-12-09T12:34:00.000Z")}`,
    );
    // A part's report names its delivery; the Overview doesn't give the part's route to name its step.
    expect(part.querySelector("figcaption")?.textContent).toBe("@dev-reviewer reported");
    expect(part.querySelector(".problem-meta")?.textContent).toBe(
      `In Delivery large · Reported on ${dated("2026-12-09T10:00:00.000Z")}`,
    );
    expect(chat.querySelector("figcaption")?.textContent).toBe("A bot reported");
    expect(chat.querySelector(".problem-meta")?.textContent).toBe(`Reported on ${dated("2026-12-09T10:00:00.000Z")}`);
    expect(chat.querySelector(".link-button")).toBeNull();
    await click(buttons("Delivery fix", tool)[0]);
    expect(onOpen).toHaveBeenCalledWith(data.deliveries[0].task);
    await click(buttons("Delivery large", part)[0]);
    expect(onOpen).toHaveBeenLastCalledWith(data.deliveries[1].task);
    expect(asked()).toEqual(["all"]);
  });

  it("names no step once the delivery's route no longer has it, nor for a report from another run", async () => {
    reports = [report("gone", { step_id: "removed" }), report("other", { run_id: "r-earlier" })];
    workflows = feature();
    data.deliveries = [delivery("fix")];
    await render();
    expect(rows().map((row) => row.querySelector(".problem-meta")?.textContent)).toEqual([
      `In Delivery fix · Reported on ${dated("2026-12-09T10:00:00.000Z")}`,
      `In Delivery fix · Reported on ${dated("2026-12-09T10:00:00.000Z")}`,
    ]);
  });

  it("dismisses a report, which leaves the list and its delivery's card at once, and hides the list once none is left", async () => {
    reports = [report("new", { text: "gh is not signed in." }), report("old", { text: "The test database is down." })];
    data.deliveries = [delivery("fix")];
    await render();
    const line = () => cards()[0].querySelector(".delivery-problem");
    expect(line()?.textContent).toBe("@dev-writer reported a problem: “gh is not signed in.” · 1 more problem");
    await click(buttons("Dismiss", rows()[0])[0]);
    expect(problemCalls.dismissProblem).toHaveBeenCalledWith("new");
    expect(rows().map((row) => row.querySelector("blockquote")?.textContent)).toEqual(["The test database is down."]);
    expect(line()?.textContent).toBe("@dev-writer reported a problem: “The test database is down.”");
    await click(buttons("Dismiss", rows()[0])[0]);
    expect(problemCalls.dismissProblem).toHaveBeenLastCalledWith("old");
    expect(section()).toBeNull();
    expect(line()).toBeNull();
  });

  it("names on a delivery's card the bot of its newest report, its own or a part's, cut to one line, and how many more", async () => {
    const long =
      `The copy has no node_modules:\n\n${"npm ci fails with EACCES on /usr/local/lib ".repeat(8)}`.trimEnd();
    reports = [
      report("part", { handle: "dev-reviewer", work_item_id: "note", run_id: "r-note", text: long }),
      report("own", { work_item_id: "large", run_id: "r-large" }),
      report("elsewhere", { work_item_id: "other-task" }),
    ];
    data.deliveries = [large("large", null), delivery("fix")];
    await render();
    const [largeCard, fix] = cards();
    const line = largeCard.querySelector<HTMLElement>(".delivery-problem")!;
    const quoted = line.querySelector("q")!.textContent!;
    expect(quoted).not.toMatch(/\n/);
    expect(Array.from(quoted)).toHaveLength(100);
    expect(quoted).toMatch(/^The copy has no node_modules: npm ci fails with EACCES .*…$/);
    expect(line.textContent).toBe(`@dev-reviewer reported a problem: “${quoted}” · 1 more problem`);
    expect(fix.querySelector(".delivery-problem")).toBeNull();
    // The Overview's list has the report in full.
    expect(rows()[0].querySelector("blockquote")?.textContent).toBe(long);
  });

  it("says in every language that a bot reported a problem on a delivery's card", async () => {
    reports = [report("one", { text: "No access." }), report("two")];
    data.deliveries = [delivery("fix")];
    await render();
    const line = () => cards()[0].querySelector(".delivery-problem")?.textContent;
    const said: string[] = [];
    for (const code of ["es", "fr", "de"]) {
      await interact(async () => {
        await i18n.changeLanguage(code);
      });
      said.push(line() ?? "");
    }
    expect(said).toEqual([
      "@dev-writer informó de un problema: «No access.» · 1 problema más",
      "@dev-writer a signalé un problème : « No access. » · 1 autre problème",
      "@dev-writer meldete ein Problem: „No access.“ · 1 weiteres Problem",
    ]);
  });

  it("reads the reports again when its project's reports change, and not for another project", async () => {
    data.deliveries = [delivery("fix")];
    await render();
    expect(asked()).toEqual(["all"]);
    reports = [report("new", { text: "The browser tool is missing." })];
    await interact(async () => {
      listener({ type: "problems_changed", project_id: "other" });
    });
    await interact(async () => {
      listener({ type: "lessons_changed", project_id: "default" });
    });
    expect(asked()).toEqual(["all"]);
    expect(section()).toBeNull();
    await interact(async () => {
      listener({ type: "problems_changed", project_id: "default" });
    });
    expect(asked()).toEqual(["all", "all"]);
    expect(rows().map((row) => row.querySelector("blockquote")?.textContent)).toEqual(["The browser tool is missing."]);
    expect(cards()[0].querySelector(".delivery-problem q")?.textContent).toBe("The browser tool is missing.");
    expect(read, "the Overview itself is not read again").toHaveBeenCalledTimes(1);
  });

  it("reads the reports again when a new delivery shows", async () => {
    reports = [report("new", { work_item_id: "next", run_id: "r-next" })];
    data.deliveries = [delivery("fix")];
    await render();
    expect(rows()[0].querySelector(".link-button")).toBeNull();
    data = { ...data, deliveries: [delivery("fix"), delivery("next")] };
    vi.useFakeTimers();
    await interact(async () => {
      listener({ type: "work_items_changed", project_id: "default" });
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(asked()).toEqual(["all", "all"]);
    expect(rows()[0].querySelector(".link-button")?.textContent).toBe("Delivery next");
    expect(cards()[1].querySelector(".delivery-problem")).not.toBeNull();
  });
});

describe("the overview's header", () => {
  it("starts a new delivery when the routes are installed and delivery is set up", async () => {
    await render();
    expect(host.querySelector('[aria-label="Refresh project status"]')).toBeNull();
    await click(buttons("New single task")[0]);
    expect(onNew).toHaveBeenCalledTimes(1);
    await click(buttons("Task board")[0]);
    expect(onBoard).toHaveBeenCalledTimes(1);
  });

  it("starts a new delivery with the pack's four routes, and with its earlier three until the pack is updated", async () => {
    workflows = [...routes, { ...routes[0], id: "w3", name: "Dev: Fix a defect" }];
    await render();
    expect(buttons("Install development workflows")).toHaveLength(0);
    await click(buttons("New single task")[0]);
    expect(onNew).toHaveBeenCalledTimes(1);
  });

  it("offers to install the routes when the project lacks them", async () => {
    workflows = [{ ...routes[0], name: "Dev: Deliver batch" }, routes[1]];
    await render();
    expect(buttons("New single task")).toHaveLength(0);
    await click(buttons("Install development workflows")[0]);
    expect(onWorkflows).toHaveBeenCalledTimes(1);
  });

  it("offers to set up delivery when the project has no Delivery setup", async () => {
    settings.mockResolvedValue({ ...setUp, settings: null });
    await render();
    expect(host.textContent).toContain("Delivery isn't set up for this project yet.");
    expect(buttons("New single task")).toHaveLength(0);
    await click(buttons("Set up delivery")[0]);
    expect(onSetup).toHaveBeenCalledTimes(1);
  });
});

describe("the overview's other lists", () => {
  it("keeps earlier deliveries in a closed section to read, each task opening its task", async () => {
    const batch = task("batch", { title: "Search notes", state: "finished", outcome: "succeeded" });
    const stage = task("stage", { title: "Define the search spec", parent_id: "batch", state: "pending" });
    data.earlier = [{ title: "Search delivery", root_task_id: "batch", tasks: [batch, stage] }];
    await render();
    const section = host.querySelector<HTMLDetailsElement>("details.overview-earlier")!;
    expect(section.open).toBe(false);
    expect(section.querySelector("summary")?.textContent).toBe("Earlier deliveries");
    expect(section.textContent).toContain("Sonata no longer tracks their progress.");
    expect(section.textContent).toContain("Search delivery");
    expect(section.textContent).toContain("Define the search spec");
    expect(section.textContent).toContain("Pending");
    expect([...section.querySelectorAll("button")].map((b) => b.textContent)).toEqual([
      "Search delivery",
      "Define the search spec",
    ]);
    await click(buttons("Define the search spec", section)[0]);
    expect(onOpen).toHaveBeenCalledWith(stage);
    await click(buttons("Search delivery", section)[0]);
    expect(onOpen).toHaveBeenCalledWith(batch);
  });

  it("lists what needs the user, with its pause to answer there, and what waits to start", async () => {
    const asks = glance("r-ask", {
      pause: { kind: "decision", step_id: "plan", decision_id: "d1" },
      approval: null,
      decision: {
        decision_id: "d1",
        step: "Plan",
        handle: "planner",
        question: "Which export format?",
        options: ["CSV", "JSON"],
        result_message_id: "m",
      },
    });
    data.needs_you = [task("ask", { title: "Plan the export", state: "needs_you", waiting: asks })];
    data.waiting = [
      task("next", { title: "Add the part", state: "pending", waiting_turn: true }),
      task("later", { title: "Write docs", state: "pending" }),
    ];
    await render();
    const side = host.querySelector(".overview-attention")!;
    expect(side.textContent).toContain("Plan the export");
    expect(side.textContent).toContain("Which export format?");
    expect(buttons("CSV", side)).toHaveLength(1);
    expect(side.textContent).toContain("Waits for its turn");
    expect(side.textContent).toContain("Write docs");
    const summary = [...host.querySelectorAll(".overview-summary > div")].map((d) => d.textContent);
    expect(summary).toEqual(["0Active deliveries", "1Needs you", "2Waiting to start"]);
  });
});

describe("refreshing the overview", () => {
  it("refreshes once for a burst of its project's changes, and never for focus, a timer, chat activity or another project", async () => {
    vi.useFakeTimers();
    await render();
    expect(read).toHaveBeenCalledTimes(1);
    await interact(async () => {
      window.dispatchEvent(new Event("focus"));
      await vi.advanceTimersByTimeAsync(60_000);
    });
    expect(read).toHaveBeenCalledTimes(1);
    await interact(async () => {
      listener({ type: "message_added", project_id: "default" } as unknown as UiEvent);
      listener({ type: "session_status", project_id: "default", session_id: "s", bot_id: "b", status: "working" });
      listener({ type: "work_items_changed", project_id: "other" });
      listener({ type: "orchestration_changed", project_id: "other", run_id: "o" });
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(1);
    await interact(async () => {
      listener({ type: "work_items_changed", project_id: "default" });
      listener({
        type: "workflow_run_changed",
        project_id: "default",
        run_id: "r",
        name: "Dev: Feature",
        status: "running",
        pause: null,
        step: null,
        session_ids: [],
      });
      listener({ type: "orchestration_changed", project_id: "default", run_id: "o" });
      listener({ type: "work_items_changed", project_id: null });
      await vi.advanceTimersByTimeAsync(299);
    });
    expect(read).toHaveBeenCalledTimes(1);
    await interact(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(read).toHaveBeenCalledTimes(2);
    await interact(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(read).toHaveBeenCalledTimes(2);
  });

  it("reads again when the bot of a delivery's running part asks the PM or the PM answers", async () => {
    const updated = (id: string, question: string | null) =>
      listener({ type: "session_updated", project_id: "default", session: session(id, question) });
    const working = part({ kind: "working", step: "Review the change", round: REVIEW_ROUND });
    const asked = part({
      kind: "question",
      step: "Review the change",
      round: REVIEW_ROUND,
      handle: "dev-reviewer",
      question: "Which?",
    });
    data.deliveries = [large("large", working)];
    vi.useFakeTimers();
    await render();
    await interact(async () => {
      updated("s-other", null);
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(1);

    data = { ...data, deliveries: [large("large", asked, { now: { kind: "part_needs_you", part: asked } })] };
    await interact(async () => {
      updated("s-note-review", "q1");
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(read).toHaveBeenCalledTimes(2);
    expect(cards()[0].textContent).toContain("Which?");

    data = { ...data, deliveries: [large("large", working)] };
    await interact(async () => {
      updated("s-note-review", null);
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(read).toHaveBeenCalledTimes(3);
    expect(cards()[0].textContent).not.toContain("Which?");
    await interact(async () => {
      updated("s-note-review", null);
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(3);
  });

  it("reads again when a delivery's bot asks the PM or the PM answers, and not for the bots' other chat", async () => {
    const updated = (id: string, question: string | null) =>
      listener({ type: "session_updated", project_id: "default", session: session(id, question) });
    data.deliveries = [delivery("one")];
    vi.useFakeTimers();
    await render();
    await interact(async () => {
      updated("s-one", null);
      updated("s-chat", null);
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(1);

    data = {
      ...data,
      deliveries: [
        delivery("one", {
          now: { kind: "question", step: "Write the spec", round: null, handle: "dev-writer", question: "Which?" },
        }),
      ],
    };
    await interact(async () => {
      updated("s-one", "q1");
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(read).toHaveBeenCalledTimes(2);
    expect(cards()[0].textContent).toContain("Which?");

    data = { ...data, deliveries: [delivery("one")] };
    await interact(async () => {
      updated("s-one", null);
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(read).toHaveBeenCalledTimes(3);
    expect(cards()[0].textContent).not.toContain("Which?");
    await interact(async () => {
      updated("s-one", null);
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(3);
  });

  it("reads again when any task's bot asks the PM, lists it under Needs you, and drops it once answered", async () => {
    const updated = (id: string, question: string | null, project_id = "default") =>
      listener({ type: "session_updated", project_id, session: session(id, question) });
    const needsYou = () => host.querySelector(".overview-summary")?.textContent;
    const plain = task("plain", { title: "Ordinary bot task", workflow_run_id: null, state: "needs_you" });
    vi.useFakeTimers();
    await render();
    expect(needsYou()).toContain("0Needs you");

    data = { ...data, needs_you: [plain] };
    await interact(async () => {
      updated("s-plain", "q1", "other");
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(1);
    await interact(async () => {
      updated("s-plain", "q1");
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(read).toHaveBeenCalledTimes(2);
    expect(needsYou()).toContain("1Needs you");
    expect(host.querySelector(".overview-attention")?.textContent).toContain("Ordinary bot task");
    // The question stays open while the chat changes otherwise, as when the PM opens it.
    await interact(async () => {
      updated("s-plain", "q1");
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(2);

    data = empty();
    await interact(async () => {
      updated("s-plain", null, "other");
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(2);
    await interact(async () => {
      updated("s-plain", null);
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(read).toHaveBeenCalledTimes(3);
    expect(needsYou()).toContain("0Needs you");
    await interact(async () => {
      updated("s-plain", null);
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(3);
  });

  it("drops a task from Needs you once its bot's question is answered, though the Overview never heard it asked", async () => {
    const plain = task("plain", { title: "Ordinary bot task", workflow_run_id: null, state: "needs_you" });
    data = { ...data, needs_you: [plain] };
    vi.useFakeTimers();
    await render();
    expect(host.querySelector(".overview-summary")?.textContent).toContain("1Needs you");
    data = empty();
    await interact(async () => {
      listener({ type: "session_updated", project_id: "default", session: session("s-plain", null) });
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(read).toHaveBeenCalledTimes(2);
    expect(host.querySelector(".overview-summary")?.textContent).toContain("0Needs you");
  });

  it("does not read again for chat updates that open or close no question", async () => {
    const updated = (id: string, question: string | null) =>
      listener({ type: "session_updated", project_id: "default", session: session(id, question) });
    data.deliveries = [delivery("one")];
    vi.useFakeTimers();
    await render();
    // Bots that talk to each other update their chats with each message, while no question opens or closes.
    await interact(async () => {
      for (const id of ["s-chat", "s-one", "s-chat", "s-one", "s-chat"]) updated(id, null);
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(1);
  });

  it("reads again when a bot's turn is cut off, and not for a message's other changes or another project's", async () => {
    const message = (status: Message["status"]) =>
      ({
        id: "m1",
        thread_id: "t",
        sender: "user",
        recipient: "b",
        sender_session: null,
        recipient_session: "s-plain",
        kind: "text",
        body: "Go",
        attachments: [],
        status,
      }) as unknown as Message;
    vi.useFakeTimers();
    await render();
    await interact(async () => {
      listener({ type: "message_updated", project_id: "default", message: message("delivered") });
      listener({ type: "message_updated", project_id: "other", message: message("interrupted") });
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(read).toHaveBeenCalledTimes(1);
    data = {
      ...data,
      needs_you: [task("plain", { title: "Ordinary bot task", workflow_run_id: null, state: "needs_you" })],
    };
    await interact(async () => {
      listener({ type: "message_updated", project_id: "default", message: message("interrupted") });
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(read).toHaveBeenCalledTimes(2);
    expect(host.querySelector(".overview-summary")?.textContent).toContain("1Needs you");
  });

  it("keeps what it showed when a refresh fails, and reads again on Retry", async () => {
    data.deliveries = [delivery("one")];
    await render();
    read.mockRejectedValueOnce(new Error("Offline"));
    vi.useFakeTimers();
    await interact(async () => {
      listener({ type: "work_items_changed", project_id: "default" });
      await vi.advanceTimersByTimeAsync(300);
    });
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("out of date");
    expect(cards()).toHaveLength(1);
    await click(buttons("Retry")[0]);
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });

  it("does not let a late answer show the previous project's deliveries", async () => {
    let finish!: (value: OverviewData) => void;
    read.mockImplementationOnce(
      () =>
        new Promise<OverviewData>((resolve) => {
          finish = resolve;
        }),
    );
    data.deliveries = [delivery("old")];
    await render();
    await render({ ...scoped, projectId: "next", projectOverview: async () => empty() });
    await interact(async () => finish(data));
    expect(host.textContent).not.toContain("Delivery old");
    expect(host.textContent).toContain("Give your project a clear next step");
  });
});
