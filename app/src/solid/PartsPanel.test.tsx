import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { Orchestration, OrchestrationTask } from "../api";
import i18n from "./i18n";
import PartsPanel from "./PartsPanel";

const bridge = vi.hoisted(() => ({ invoke: vi.fn().mockResolvedValue({}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: bridge.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
const part = (key: string, state: OrchestrationTask["state"] = "waiting"): OrchestrationTask => ({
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
const plan = (): Orchestration => ({
  id: "plan",
  project_id: "default",
  session_id: "planner",
  request_message_id: "request",
  title: "Export",
  goal: "Export notes",
  revision: 3,
  status: "active",
  control: { approved: false, materialized: false, legacy: false, mode: null, released_task: null },
  tasks: [part("button"), part("rows")],
  executions: [],
  approvable_tasks: ["button"],
  final_message_id: null,
  final_report: null,
  final_files: [],
  created_at: "now",
  ended_at: null,
});
let dispose: () => void, host: HTMLDivElement;
const changed = vi.fn(),
  failed = vi.fn();
beforeAll(() => i18n.changeLanguage("en"));
afterEach(async () => {
  await interact(async () => dispose?.());
  host?.remove();
  vi.clearAllMocks();
});
async function mount(run: Orchestration, taskKey?: string) {
  host = document.createElement("div");
  document.body.append(host);
  await interact(
    async () =>
      (dispose = mountView(host, () => (
        <PartsPanel run={run} taskKey={taskKey} onChanged={changed} onError={failed} />
      ))),
  );
}
const button = (label: string) => [...host.querySelectorAll("button")].find((b) => b.textContent === label);
async function click(label: string) {
  await interact(async () => button(label)!.click());
}

describe("delivery task controls", () => {
  it("shows the entire draft, and approving it sends no start authorization", async () => {
    await mount(plan());
    expect(host.textContent).toContain("Build button");
    expect(host.textContent).toContain("Build rows");
    expect(button("Work on all tasks")).toBeUndefined();
    await click("Approve task plan");
    expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith("control_parts", {
      runId: "plan",
      revision: 3,
      action: { kind: "approve_plan" },
    });
    expect(changed).toHaveBeenCalledOnce();
  });
  it.each([
    ["Work one task at a time", "one"],
    ["Work on all tasks", "all"],
  ])("%s grants only its selected mode", async (label, mode) => {
    const run = plan();
    run.control!.approved = true;
    run.control!.materialized = true;
    await mount(run);
    await click(label);
    expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith("control_parts", {
      runId: "plan",
      revision: 3,
      action: { kind: "start", mode },
    });
  });
  it("binds task approval to the current result and offers no start before review", async () => {
    const run = plan();
    run.control!.approved = true;
    run.control!.mode = "one";
    run.tasks[0] = part("button", "awaiting_review");
    await mount(run);
    expect(button("Work on all tasks")).toBeUndefined();
    expect(button("Work one task at a time")).toBeUndefined();
    await click("Approve task");
    expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith("control_parts", {
      runId: "plan",
      revision: 3,
      action: { kind: "approve_task", task: "button", result_message_id: "result-1" },
    });
  });
  it("says when no bot review passed the result it offers to approve", async () => {
    const run = plan();
    run.control!.approved = true;
    run.control!.mode = "all";
    run.tasks[0] = part("button", "awaiting_review");
    await mount(run);
    expect(host.textContent).not.toContain("No bot review passed this result.");
    expect(button("Approve task")!.disabled).toBe(false);
    await interact(async () => dispose());
    host.remove();
    run.unreviewed_tasks = ["button"];
    await mount(run);
    expect(host.textContent).toContain("No bot review passed this result. Check it before you approve it.");
    await click("Approve task");
    expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith("control_parts", {
      runId: "plan",
      revision: 3,
      action: { kind: "approve_task", task: "button", result_message_id: "result-1" },
    });
  });
  it("sends feedback for the same result and requires nonempty feedback", async () => {
    const run = plan();
    run.tasks[0] = part("button", "awaiting_review");
    await mount(run, "button");
    expect(button("Request changes")!.disabled).toBe(true);
    await interact(async () => {
      const field = host.querySelector("textarea")!;
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
        field,
        "Fix keyboard navigation",
      );
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Request changes");
    expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith("control_parts", {
      runId: "plan",
      revision: 3,
      action: {
        kind: "revise_task",
        task: "button",
        result_message_id: "result-1",
        comment: "Fix keyboard navigation",
      },
    });
  });
  it("can stop automatic advancement while the current task runs", async () => {
    const run = plan();
    run.control!.approved = true;
    run.control!.mode = "all";
    run.tasks[0].state = "running";
    await mount(run);
    await click("Pause after this task");
    expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith("control_parts", {
      runId: "plan",
      revision: 3,
      action: { kind: "pause" },
    });
  });
  it.each(["cancelled", "failed"] as const)(
    "runs a %s next task again, which holds the tasks after it",
    async (state) => {
      const run = plan();
      run.control!.approved = true;
      run.control!.materialized = true;
      run.control!.mode = "all";
      run.tasks[0] = part("button", state);
      await mount(run);
      expect(host.textContent).toContain("This task stopped: button. The tasks after it wait until you run it again.");
      expect(button("Work one task at a time")).toBeUndefined();
      expect(button("Work on all tasks")).toBeUndefined();
      await click("Run this task again");
      expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith("control_parts", {
        runId: "plan",
        revision: 3,
        action: { kind: "start", mode: "one" },
      });
      expect(changed).toHaveBeenCalledOnce();
    },
  );
  it("offers to run a stopped task again on its own card only", async () => {
    const run = plan();
    run.control!.approved = true;
    run.control!.materialized = true;
    run.tasks[0] = part("button", "cancelled");
    await mount(run, "button");
    expect(button("Run this task again")).toBeDefined();
    await interact(async () => dispose());
    host.remove();
    await mount(run, "rows");
    expect(button("Run this task again")).toBeUndefined();
  });
  it.each(["running", "waiting", "succeeded"] as const)(
    "shows nothing on a %s task's own card, where the PM has nothing to do",
    async (state) => {
      const run = plan();
      run.control!.approved = true;
      run.control!.materialized = true;
      run.control!.mode = "all";
      run.tasks[0] = part("button", state);
      if (state === "succeeded") run.tasks[1] = part("rows", "running");
      await mount(run, "button");
      expect(host.querySelector(".parts-controls")).toBeNull();
    },
  );
  it("cannot approve a plan that is still being revised", async () => {
    const run = plan();
    run.control!.changes_requested = true;
    await mount(run);
    expect(button("Approve task plan")!.disabled).toBe(true);
    expect(host.textContent).toContain("Revising the task plan");
  });
});

describe("independent implementation plan review", () => {
  function reviewed(phase: import("../api").PlanReview["phase"]) {
    const run = plan();
    run.control!.plan_review = {
      phase,
      round: 2,
      config: { max_rounds: 3 },
      accepted: ["csv:R1"],
      requirements: { "csv:R1": "sha", "csv:R2": "sha" },
      assignments: { "csv:R2": ["rows"] },
      error: null,
      history: [
        {
          session_id: "review",
          number: 2,
          reviewer: "dev-reviewer",
          started_at: run.created_at,
          tasks: run.tasks,
          writer_response: "F1: Added API prerequisite.",
          result: null,
        },
      ],
    };
    return run;
  }

  it.each(["drafting", "validating", "reviewing", "revising", "blocked", "review_limit_reached"] as const)(
    "offers no approval or execution during %s",
    async (phase) => {
      const run = reviewed(phase);
      run.control!.approved = true; // even a stale flag must not re-enable execution
      await mount(run);
      expect(button("Approve task plan")).toBeUndefined();
      expect(button("Work on all tasks")).toBeUndefined();
      expect(button("Work one task at a time")).toBeUndefined();
      expect(host.textContent).toContain("@dev-reviewer");
      if (phase === "blocked" || phase === "review_limit_reached") {
        await click(phase === "blocked" ? "Retry review" : "Request another round");
        expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith("control_parts", {
          runId: "plan",
          revision: 3,
          action: { kind: "retry_plan_review" },
        });
      }
    },
  );

  it("shows assigned and accepted requirements, responses and suggestions before approval", async () => {
    const run = reviewed("awaiting_approval");
    const round = run.control!.plan_review!.history[0];
    round.result = {
      message_id: "m",
      receipt: {
        report: { stage: "review_plan", verdict: "passed", specs: [], checks: [], coverage: [], limitations: [] },
        artifacts: [],
        submitted_at: "2026-01-01",
      } as unknown as import("../api").RecordedReceipt,
      report: {
        summary: "Ready",
        findings: [
          {
            severity: "suggestion",
            tasks: ["rows"],
            requirements: ["csv:R2"],
            problem: "Missing example",
            consequence: "Harder to read",
            evidence: "csv.ts:12",
            recommendation: "Show one row",
          },
        ],
      },
    };
    await mount(run);
    for (const text of [
      "2/2",
      "Previously accepted",
      "F1: Added API prerequisite.",
      "Suggestions",
      "csv.ts:12",
      "Show one row",
    ]) {
      expect(host.textContent).toContain(text);
    }
    await click("Approve task plan");
    expect(bridge.invoke).toHaveBeenCalledExactlyOnceWith("control_parts", {
      runId: "plan",
      revision: 3,
      action: { kind: "approve_plan" },
    });
  });

  it("keeps historical rounds visible on a completed delivery without controls", async () => {
    const run = reviewed("approved");
    run.status = "completed";
    await mount(run);
    expect(host.textContent).toContain("Plan review history");
    expect(host.textContent).toContain("F1: Added API prerequisite.");
    expect(host.querySelector("button")).toBeNull();
  });
});
