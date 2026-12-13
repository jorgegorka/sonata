import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type RecordedReceipt, type Orchestration, type OrchestrationTask, type WorkItem } from "../api";
import i18n from "./i18n";
import WorkItemReceipts from "./WorkItemReceipts";
import ReceiptDetails, { receiptDecisions } from "./ReceiptDetails";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn().mockResolvedValue(undefined) }));
const record: RecordedReceipt = {
  id: "receipt-original",
  submitted_at: "2026-11-30T12:00:00Z",
  bot_id: "reviewer",
  session_id: "session-original",
  provider: "claude",
  model: "review-model",
  report: {
    version: 1,
    stage: "review_change",
    verdict: "changes_needed",
    scope_key: "batch:task",
    review_round: 2,
    candidate: {
      repository: "/original",
      worktree: "/candidate",
      branch: "feature",
      base_sha: "a".repeat(40),
      head_sha: "b".repeat(40),
      dirty: false,
    },
    specs: [{ id: "notes", file: "/source/spec" }],
    checks: [
      { name: "Browser journey", status: "blocked", reason: "Browser unavailable", evidence: [] },
      {
        name: "Tests",
        status: "passed",
        command: "npm test",
        exit_code: 0,
        evidence: ["/source/log", "https://example.com/check"],
      },
    ],
    coverage: [
      { spec_id: "notes", requirement_id: "R1", status: "skipped", reason: "Browser unavailable", evidence: [] },
    ],
    limitations: ["No browser acceptance"],
  },
  artifacts: [
    { reference: "/source/spec", attachment: { name: "spec.md", path: "/snapshot/spec", sha256: "c".repeat(64) } },
    { reference: "/source/log", attachment: { name: "tests.log", path: "/snapshot/log" } },
  ],
};
let host: HTMLDivElement;
let dispose: () => void;
beforeEach(async () => {
  await i18n.changeLanguage("en");
  host = document.createElement("div");
  document.body.append(host);
});
afterEach(async () => {
  await interact(async () => dispose());
  host.remove();
  vi.restoreAllMocks();
});
async function mount(receipts: RecordedReceipt[] = [record]) {
  await interact(
    async () =>
      (dispose = mountView(host, () => <ReceiptDetails receipts={receipts} messageId="aggregate" onError={vi.fn()} />)),
  );
}
async function expand() {
  await interact(async () => {
    const details = host.querySelector("details")!;
    details.open = true;
    details.dispatchEvent(new Event("toggle"));
  });
}

it("keeps agent verdicts, candidate claims and engine provenance distinct", async () => {
  vi.spyOn(api, "receiptArtifacts").mockResolvedValue([]);
  await mount();
  expect(host.textContent).toContain("Parent acceptance is a separate decision");
  expect(host.textContent).toContain("Changes needed");
  expect(host.textContent).toContain("Candidate reported by agent");
  expect(host.textContent).toContain("round 2");
  expect(host.textContent).toContain("notes:R1");
  expect(host.textContent).toContain("Skipped");
  expect(host.textContent).toContain("Exit code: 0");
  expect(host.textContent).toContain("SHA-256 recorded at submission");
  expect(host.textContent).toContain("No recorded hash");
  expect(host.textContent).toContain("External link · not snapshotted");
  expect(host.textContent).toContain("No browser acceptance");
});

const stamp = {
  run_id: "run-1",
  step: "Review",
  scope_key: "run-1/review",
  review_round: 3,
  candidate: {
    repository: "/repo",
    worktree: "/copy",
    branch: "sonata/notes",
    base_sha: "d".repeat(40),
    head_sha: "e".repeat(40),
    dirty: true,
  },
};
const part = (label: string) => host.querySelector(`[aria-label="${label}"]`)?.textContent ?? null;

it("shows what Sonata recorded apart from what the bot reported", async () => {
  vi.spyOn(api, "receiptArtifacts").mockResolvedValue([]);
  await mount([{ ...record, stamp }]);
  const recorded = part("Recorded by Sonata");
  expect(recorded).toContain("Review");
  expect(recorded).toContain("round 3");
  expect(recorded).toContain("run-1");
  expect(recorded).toContain("sonata/notes");
  expect(recorded).toContain("e".repeat(40));
  expect(recorded).toContain("Uncommitted changes");
  expect(recorded).not.toContain("b".repeat(40));
  const reported = part("Reported by the bot");
  expect(reported).toContain("batch:task");
  expect(reported).toContain("round 2");
  expect(reported).toContain("/candidate");
  expect(reported).toContain("b".repeat(40));
  expect(reported).toContain("Clean reported");
  expect(reported).not.toContain("e".repeat(40));
});

it("shows only what Sonata recorded when the bot reported no candidate, scope or round", async () => {
  vi.spyOn(api, "receiptArtifacts").mockResolvedValue([]);
  const v2 = {
    ...record,
    report: { ...record.report, version: 2, candidate: null, scope_key: null, review_round: null },
  };
  await mount([
    {
      ...v2,
      stamp: { ...stamp, scope_key: null, review_round: null, candidate: { ...stamp.candidate, dirty: false } },
    },
  ]);
  expect(part("Recorded by Sonata")).toContain("No uncommitted changes");
  expect(part("Reported by the bot")).toBeNull();
  expect(host.textContent).not.toContain("Candidate reported by agent");
  await mount([{ ...v2, stamp: { ...stamp, candidate: null } }]);
  expect(part("Recorded by Sonata")).toContain("round 3");
  expect(part("Recorded by Sonata")).not.toContain("Repository");
  await mount([v2]);
  expect(part("Recorded by Sonata")).toBeNull();
  expect(host.textContent).not.toContain("Candidate reported by agent");
});

it("names Sonata's record and the bot's report in all supported languages", async () => {
  for (const language of ["en", "es", "fr", "de"]) {
    await i18n.changeLanguage(language);
    await mount([{ ...record, stamp }]);
    expect(host.textContent).not.toContain("receipt.");
    expect(part(i18n.t("receipt.recorded"))).toContain(i18n.t("receipt.changes"));
    expect(part(i18n.t("receipt.reported"))).toContain(i18n.t("receipt.clean"));
  }
});

it("opens a source artifact by its stored receipt identity inside an aggregate result", async () => {
  vi.spyOn(api, "receiptArtifacts").mockResolvedValue([
    { receipt_id: record.id, index: 0, available: true },
    { receipt_id: record.id, index: 1, available: false },
  ]);
  const open = vi.spyOn(api, "openReceiptArtifact").mockResolvedValue(undefined);
  await mount();
  await expand();
  expect(api.receiptArtifacts).toHaveBeenCalledWith("aggregate");
  expect(host.textContent).toContain("Snapshot unavailable");
  const buttons = [...host.querySelectorAll("button")].filter((b) => b.textContent === "Open");
  expect(buttons).toHaveLength(1);
  await interact(async () => buttons[0].click());
  expect(open).toHaveBeenCalledWith("aggregate", "receipt-original", 0, false);
});

it("labels old results without receipts and reports missing local bindings without opening arbitrary paths", async () => {
  await mount([]);
  expect(host.textContent).toContain("No structured receipt");
  const missing = structuredClone(record);
  missing.report.checks[1].evidence = ["/not-attached", "javascript:alert(1)"];
  await mount([missing]);
  expect(host.textContent).toContain("No attached snapshot");
  expect([...host.querySelectorAll("a")].some((a) => a.href.startsWith("javascript:"))).toBe(false);
});

const KNOWN = "1 of 4 tests fails: 'keeps the zero in small cents' (test/price.test.js:17).";
const knownFailure: RecordedReceipt = {
  ...record,
  stamp,
  report: {
    ...record.report,
    version: 2,
    verdict: "passed",
    candidate: null,
    scope_key: null,
    review_round: null,
    coverage: [],
    limitations: [],
    checks: [
      {
        name: "tests",
        status: "failed_before",
        command: "npm test",
        exit_code: 1,
        reason: KNOWN,
        evidence: ["/source/log"],
      },
      { name: "review", status: "passed", evidence: ["/source/log"] },
    ],
  },
};

it("says plainly that a passed receipt has a check that already failed before the change, and quotes the bot's reason", async () => {
  vi.spyOn(api, "receiptArtifacts").mockResolvedValue([]);
  await mount([knownFailure]);
  const shown = host.querySelector(".receipt-record");
  expect(shown?.querySelector(".receipt-failed-before")?.textContent).toBe(
    "Passed. 1 check already failed before this change: tests",
  );
  expect(shown?.textContent).toContain("tests · Already failed before this change");
  expect(shown?.querySelector("blockquote")?.textContent).toBe(KNOWN);
  const two = structuredClone(knownFailure);
  two.report.checks.splice(1, 0, { ...two.report.checks[0], name: "lint", command: "npm run lint" });
  await mount([two]);
  expect(host.querySelector(".receipt-failed-before")?.textContent).toBe(
    "Passed. 2 checks already failed before this change: tests, lint",
  );
  await mount([{ ...knownFailure, report: { ...knownFailure.report, verdict: "changes_needed" } }]);
  expect(host.querySelector(".receipt-failed-before")).toBeNull();
});

it("says in all supported languages that a check already failed before the change", async () => {
  for (const language of ["en", "es", "fr", "de"]) {
    await i18n.changeLanguage(language);
    await mount([knownFailure]);
    expect(host.textContent).not.toContain("receipt.");
    expect(host.textContent).toContain(i18n.t("receipt.status.failed_before"));
    expect(host.querySelector(".receipt-failed-before")?.textContent).toBe(
      i18n.t("receipt.failedBefore", { count: 1, checks: "tests" }),
    );
  }
});

const showsDefect: RecordedReceipt = {
  ...knownFailure,
  report: {
    ...knownFailure.report,
    stage: "implement_change",
    checks: [
      {
        name: "new test",
        status: "failed_as_expected",
        command: "npm test -- price.test.js",
        exit_code: 1,
        reason: "Shows 1.5 instead of 1.50.",
        evidence: ["/source/log"],
      },
    ],
  },
};

it("labels a test that fails as expected as showing the defect, in all supported languages", async () => {
  vi.spyOn(api, "receiptArtifacts").mockResolvedValue([]);
  await mount([showsDefect]);
  expect(host.textContent).toContain("new test · Failed as expected (shows the defect)");
  expect(host.querySelector(".receipt-failed-before")).toBeNull();
  for (const language of ["en", "es", "fr", "de"]) {
    await i18n.changeLanguage(language);
    await mount([showsDefect]);
    expect(host.textContent).not.toContain("receipt.");
    expect(host.textContent).toContain(i18n.t("receipt.status.failed_as_expected"));
  }
});

it("provides receipt labels in all supported languages", async () => {
  for (const language of ["en", "es", "fr", "de"]) {
    await i18n.changeLanguage(language);
    await mount();
    expect(host.textContent).not.toContain("receipt.");
    expect(host.textContent).toContain(i18n.t("receipt.status.changes_needed"));
    expect(host.querySelector("summary")?.textContent).toContain("1");
  }
});

it("uses the source task's existing review rather than acceptance of a dependent task", async () => {
  const task = (
    key: string,
    session: string,
    state: OrchestrationTask["state"],
    review: string,
  ): OrchestrationTask => ({
    spec: {
      key,
      title: key,
      instructions: "Check",
      acceptance_criteria: ["Checked"],
      executor: { kind: "bot", handle: key },
      depends_on: [],
      files: [],
    },
    state,
    session_id: session,
    workflow_run_id: null,
    request_message_id: null,
    result_message_id: null,
    result: "Report",
    attachments: [],
    receipts: [record],
    review,
    archived_at: null,
  });
  const source = task("source", "source-first-step", "failed", "Rejected: wrong candidate");
  const dependent = task("dependent", "dependent-session", "succeeded", "Accepted dependent");
  const run: Orchestration = {
    id: "run",
    project_id: "default",
    session_id: "parent",
    request_message_id: "request",
    title: "Run",
    goal: "Goal",
    revision: 5,
    status: "completed",
    tasks: [source, dependent],
    executions: [{ ...source, session_ids: ["source-first-step", record.session_id] }],
    final_message_id: "aggregate",
    final_report: "Done",
    final_files: [],
    final_receipts: [record],
    created_at: "t",
    ended_at: "t",
  };
  await interact(
    async () =>
      (dispose = mountView(host, () => (
        <ReceiptDetails receipts={[record]} messageId="aggregate" decisions={receiptDecisions(run)} onError={vi.fn()} />
      ))),
  );
  expect(host.textContent).toContain("Rejected: wrong candidate");
  expect(host.textContent).not.toContain("Accepted dependent");
  expect(host.textContent).toContain("Changes needed");
});

it("loads standalone and aggregate receipts in the task drawer, including legacy results", async () => {
  const load = vi.spyOn(api, "receiptRecords").mockResolvedValueOnce([record]).mockResolvedValueOnce([]);
  const item: WorkItem = {
    id: "parent",
    project_id: "default",
    parent_id: null,
    title: "Batch",
    instructions: "Check",
    state: "finished",
    outcome: "succeeded",
    primary_session_id: "parent",
    session_ids: ["parent"],
    workflow_run_id: null,
    orchestration_id: null,
    execution: null,
    manual_start: false,
    created_at: "t",
    finished_at: "t",
    archived_at: null,
    result_message_id: "aggregate",
    depends_on: [],
    review_depth: "one",
  };
  await interact(
    async () => (dispose = mountView(host, () => <WorkItemReceipts item={item} items={[item]} onError={vi.fn()} />)),
  );
  expect(load).toHaveBeenCalledWith("aggregate");
  expect(host.textContent).toContain("receipt-original");
  await interact(
    async () =>
      (dispose = mountView(host, () => (
        <WorkItemReceipts item={{ ...item, result_message_id: "legacy" }} items={[item]} onError={vi.fn()} />
      ))),
  );
  expect(load).toHaveBeenCalledWith("legacy");
  expect(host.textContent).toContain("No structured receipt");
  expect(host.textContent).not.toContain("receipt-original");
});

it("does not attach a reopened source task's newer decision to an older receipt", () => {
  const source = {
    spec: { key: "source" },
    session_id: record.session_id,
    receipts: [{ ...record, id: "new-receipt" }],
    state: "succeeded",
    review: "Accepted newer submission",
  };
  const run = { tasks: [source], final_receipts: [record], executions: [] } as unknown as Orchestration;
  expect(receiptDecisions(run)[record.id]).toBeUndefined();
  expect(receiptDecisions(run)["new-receipt"].review).toBe("Accepted newer submission");
});

it("uses the selected project's API for records and evidence", async () => {
  const { ProjectContext } = await import("./context");
  const { createProjectStore } = await import("./stores");
  const scoped = {
    ...api,
    receiptArtifacts: vi.fn().mockResolvedValue([]),
    receiptRecords: vi.fn().mockResolvedValue([record]),
  };
  const item = {
    result_message_id: "project-result",
    session_ids: [record.session_id],
    parent_id: null,
    orchestration_id: null,
    execution: { state: "running", receipts: [] },
  } as unknown as WorkItem;
  await interact(
    async () =>
      (dispose = mountView(host, () => (
        <ProjectContext value={createProjectStore("selected", vi.fn(), scoped)}>
          <WorkItemReceipts item={item} items={[item]} onError={vi.fn()} />
        </ProjectContext>
      ))),
  );
  await expand();
  expect(scoped.receiptRecords).toHaveBeenCalledWith("project-result");
  expect(scoped.receiptArtifacts).toHaveBeenCalledWith("project-result");
  expect(host.textContent).toContain("No parent review for this top-level task");
});
