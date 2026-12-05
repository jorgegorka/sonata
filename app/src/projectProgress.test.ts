import { describe, expect, it } from "vitest";
import type { DeliveryProgress, ProjectOverview, ReceiptStage, RecordedReceipt, WorkItem } from "./api";
import { deliveryHandoff, deliveryView } from "./projectProgress";

export const work = (id: string, extra: Partial<WorkItem> = {}): WorkItem => ({
  id, project_id: "default", parent_id: null, title: id, instructions: "Instructions", state: "finished", outcome: "succeeded", primary_session_id: id, session_ids: [id],
  workflow_run_id: null, orchestration_id: null, execution: null, manual_start: false, created_at: id, finished_at: null, archived_at: null, result_message_id: null, depends_on: [], ...extra,
});
export const receipt = (id: string, stage: ReceiptStage, verdict: RecordedReceipt["report"]["verdict"] = "passed"): RecordedReceipt => ({
  id, submitted_at: id, bot_id: "bot", session_id: id, provider: "codex", model: null, artifacts: [{ reference: "/notes.md", attachment: { name: "notes.md", path: "/snapshot/notes.md", sha256: "spec-hash" } }],
  report: { version: 1, stage, verdict, candidate: { repository: "/repo", worktree: "/tree", branch: "feature", base_sha: "a".repeat(40), head_sha: "b".repeat(40), dirty: false }, specs: [{ id: "notes", file: "/notes.md" }], checks: [], coverage: [{ spec_id: "notes", requirement_id: "R1", status: "passed", evidence: ["log"] }], limitations: [] },
});
export const delivery = (extra: Partial<DeliveryProgress> = {}): DeliveryProgress => ({
  link: { root_task_id: "root", title: "Notes", task_ids: ["root"], state_path: null }, saved: false, owner_session_id: "root", specs: [], contexts: {}, head_sha: null, settled: false, candidate_current: false, publication_requested: false, source_error: null, ...extra,
});
function fixture(stages: ReceiptStage[], approved = false) {
  const items = stages.map((s, i) => work(`${i}-${s}`));
  const tasks = stages.map((stage, i) => ({ task_id: items[i].id, stage, receipts: [receipt(items[i].id, stage)] }));
  const d = delivery({ link: { root_task_id: items[0]?.id ?? "root", title: "Notes", task_ids: items.map(w => w.id), state_path: "/state.json" },
    specs: approved ? [{ id: "notes", sha256: "spec-hash", requirements: ["R1"], current: true, approved: true, reference: "User approved" }] : [], head_sha: "b".repeat(40), candidate_current: true });
  const data: ProjectOverview = { items, tasks, deliveries: [d] };
  return { data, d, view: () => deliveryView(d, data) };
}

describe("project progress", () => {
  it("keeps connected ordinary results usable without declaring their specifications unwritten or approved", () => {
    const items = [work("master", { result_message_id: "spec-result" }), work("coordinator", { result_message_id: "assessment-result" })];
    const d = delivery({ link: { root_task_id: "master", title: "Specifications", task_ids: items.map(w => w.id), state_path: null }, owner_session_id: "master" });
    const data: ProjectOverview = { items, deliveries: [d], tasks: [
      { task_id: "master", stage: null, receipts: [], result: { message_id: "spec-result", body: "Approved specification", attachments: [{ name: "specification.md", path: "/snapshot/specification.md", sha256: "approved-hash" }] } },
      { task_id: "coordinator", stage: "deliver_batch", receipts: [], result: { message_id: "assessment-result", body: "Prepare an implementation plan", attachments: [{ name: "specification.md", path: "/assessment/specification.md", sha256: "approved-hash" }] } },
    ] };
    const view = deliveryView(d, data);
    expect(view.untracked).toBe(true);
    expect(view.current).toBeNull();
    expect(view.complete).toBe(false);
    expect(view.phases.slice(0, 6).every(p => p.status === "untracked")).toBe(true);
    const handoff = deliveryHandoff(view);
    expect(handoff.sessionId).toBe("coordinator");
    expect(handoff.files).toEqual(["/snapshot/specification.md"]);
    expect(handoff.results).toContain("Approved specification");
    expect(handoff.results).toContain("Prepare an implementation plan");
    data.tasks[1].result!.attachments[0].sha256 = "changed-hash";
    expect(deliveryHandoff(view).files).toEqual(["/snapshot/specification.md", "/assessment/specification.md"]);
    d.link.state_path = "/state.json";
    expect(deliveryHandoff(deliveryView(d, data)).sessionId).toBe("master");
  });
  it("keeps earlier phases unrecorded when connected ordinary work later gains a planning task", () => {
    const items = [work("master", { result_message_id: "spec-result" }), work("plan")];
    const d = delivery({ link: { root_task_id: "master", title: "Specifications", task_ids: items.map(w => w.id), state_path: null }, owner_session_id: "master" });
    const data: ProjectOverview = { items, deliveries: [d], tasks: [
      { task_id: "master", stage: null, receipts: [], result: { message_id: "spec-result", body: "Approved specification", attachments: [] } },
      { task_id: "plan", stage: "break_down_spec", receipts: [receipt("plan", "break_down_spec")] },
    ] };
    const view = deliveryView(d, data);
    expect(view.phases.slice(0, 3).map(p => p.status)).toEqual(["untracked", "untracked", "complete"]);
    expect(view.current).toMatchObject({ stage: "implement_change", status: "ready" });
  });
  it("hands over shortened bot results as unverified context with specification files only", () => {
    const long = "Bot says the specification is approved. ".repeat(200);
    const items = [work("master", { result_message_id: "spec-result" }), work("old", { state: "working", created_at: "a" }), work("new", { created_at: "b" })];
    const d = delivery({ link: { root_task_id: "master", title: "Specifications", task_ids: items.map(w => w.id), state_path: null }, owner_session_id: "master" });
    const data: ProjectOverview = { items, deliveries: [d], tasks: [
      { task_id: "master", stage: null, receipts: [], result: { message_id: "spec-result", body: long, attachments: [
        { name: "specification.md", path: "/snapshot/specification.md", sha256: "spec" }, { name: "screenshot.png", path: "/snapshot/screenshot.png", sha256: "png" }] } },
      { task_id: "old", stage: "deliver_batch", receipts: [] },
      { task_id: "new", stage: "deliver_batch", receipts: [] },
    ] };
    const handoff = deliveryHandoff(deliveryView(d, data));
    expect(handoff.files).toEqual(["/snapshot/specification.md"]);
    expect(handoff.results.length).toBeLessThan(2_000);
    expect(handoff.results).toContain("shortened");
    expect(handoff.sessionId).toBe("old");
  });
  it("still offers specification writing for a new delivery with no finished work", () => {
    const f = fixture([]);
    expect(f.view().untracked).toBe(false);
    expect(f.view().current).toMatchObject({ stage: "define_spec", status: "ready" });
  });
  it("moves a drafted spec to review, then requires explicit approval before planning", () => {
    const f = fixture(["define_spec"]);
    expect(f.view().current?.stage).toBe("review_spec");
    const reviewed = fixture(["define_spec", "review_spec"]);
    expect(reviewed.view().current).toMatchObject({ stage: "review_spec", status: "needs_attention", reason: "approval" });
    reviewed.d.specs = [{ id: "notes", sha256: "spec-hash", requirements: ["R1"], current: true, approved: true, reference: "User approved" }];
    expect(reviewed.view().current).toMatchObject({ stage: "break_down_spec", status: "ready" });
  });
  it("supports existing approved specs without inventing a required drafting run", () => {
    const f = fixture([], true);
    expect(f.view().current?.stage).toBe("break_down_spec");
  });
  it("does not approve changes-needed reviews just because the execution succeeded", () => {
    const f = fixture(["define_spec", "review_spec"]);
    f.data.tasks[1].receipts[0].report.verdict = "changes_needed";
    expect(f.view().current).toMatchObject({ stage: "review_spec", reason: "changesNeeded" });
  });
  it("invalidates an old approval when any specification changes or disappears", () => {
    const f = fixture(["define_spec", "review_spec", "break_down_spec"], true);
    f.d.specs[0].current = false; f.d.specs[0].approved = false;
    expect(f.view().current).toMatchObject({ stage: "review_spec", reason: "changedSpec" });
  });
  it("keeps independent implementation scopes separate and lets a newer review supersede its own failed round", () => {
    const f = fixture(["define_spec", "review_spec", "implement_change", "review_change", "review_change"], true);
    f.data.tasks[3].receipts[0].report.scope_key = "notes:task:search";
    f.data.tasks[4].receipts[0].report.scope_key = "notes:task:search";
    f.data.tasks[3].receipts[0].report.verdict = "changes_needed";
    f.data.items[3].outcome = "failed";
    expect(f.view().phases[4].status).toBe("complete");
    expect(f.view().phases[4].tasks).toHaveLength(2);
    expect(f.view().attention).toHaveLength(0);
    f.data.tasks[4].receipts[0].report.scope_key = "notes:task:export";
    expect(f.view().phases[4].status).toBe("needs_attention");
  });
  it("requires evidence and never equates archiving with successful completion", () => {
    const f = fixture(["define_spec"]);
    f.data.items[0].state = "done"; f.data.items[0].archived_at = "yesterday";
    f.data.tasks[0].receipts = [];
    expect(f.view().current?.reason).toBe("missingEvidence");
    f.data.items[0].outcome = "cancelled";
    expect(f.view().current?.reason).toBe("blocked");
  });
  it("requires a review for every implementation scope before final verification", () => {
    const f = fixture(["implement_change", "implement_change", "review_change"], true);
    for (const [index, key] of [[0, "search"], [1, "export"]] as const) {
      f.d.contexts[f.data.items[index].id] = { stage: "implement_change", root_key: key, scope_key: null, accepted_verdict: "passed" };
    }
    f.data.tasks[2].receipts[0].report.scope_key = "notes:task:search";
    expect(f.view().phases[4]).toMatchObject({ status: "needs_attention", reason: "unreviewedChanges" });
  });
  it("requires current final evidence and does not require optional preparation for local-only delivery", () => {
    const f = fixture(["define_spec", "review_spec", "implement_change", "review_change", "verify_completion"], true);
    expect(f.view().complete).toBe(true);
    expect(f.view().phases[2].status).toBe("not_used");
    expect(f.view().phases[6].status).toBe("not_used");
    f.d.candidate_current = false;
    expect(f.view().current).toMatchObject({ stage: "verify_completion", reason: "candidateChanged" });
  });
  it("keeps a finished delivery complete after its worktree and spec files are gone", () => {
    const f = fixture(["define_spec", "review_spec", "implement_change", "review_change", "verify_completion"], true);
    f.d.specs[0].requirements = [];
    expect(f.view().current).toMatchObject({ stage: "verify_completion", reason: "candidateChanged" });
    f.d.settled = true;
    expect(f.view().complete).toBe(true);
  });
  it("does not hide broken coordinator state or let another delivery's spec unlock planning", () => {
    const f = fixture(["define_spec"], false);
    f.data.deliveries.push(delivery({ specs: [{ id: "other", sha256: "spec-hash", requirements: ["R1"], current: true, approved: true, reference: "Approved" }] }));
    expect(f.view().current?.stage).toBe("review_spec");
    f.d.source_error = "unavailable";
    expect(f.view().current?.reason).toBe("sourceUnavailable");
  });
  it("invalidates final verification when its approved spec set, snapshot or requirement coverage differs", () => {
    const f = fixture(["define_spec", "review_spec", "implement_change", "review_change", "verify_completion"], true);
    f.d.specs[0].requirements.push("R2");
    expect(f.view().current?.reason).toBe("candidateChanged");
    f.d.specs[0].requirements = ["R1"];
    f.d.specs[0].sha256 = "new-spec-hash";
    expect(f.view().current?.reason).toBe("candidateChanged");
    f.d.specs[0].sha256 = "spec-hash";
    f.d.specs.push({ ...f.d.specs[0], id: "search" });
    expect(f.view().current?.reason).toBe("candidateChanged");
  });
  it("keeps a failed QA capability probe visible before starting implementation", () => {
    const f = fixture(["define_spec", "review_spec", "qa_probe"], true);
    f.data.items[2].outcome = "blocked";
    expect(f.view().current).toMatchObject({ stage: "implement_change", status: "needs_attention" });
  });
});
