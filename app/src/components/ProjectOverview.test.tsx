// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { beforeEach, afterEach, describe, expect, it, vi } from "vitest";
import { api, type ProjectOverview as OverviewData, type RunGlance, type UiEvent, type WorkItem, type Workflow } from "../api";
import { ProjectApiContext } from "../projectContext";
import ProjectOverview from "./ProjectOverview";
import i18n from "../i18n";

vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => "/state.json" }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const rootItem: WorkItem = { id: "root", project_id: "default", parent_id: null, title: "Notes", instructions: "Deliver notes", state: "working", outcome: null,
  primary_session_id: "owner", session_ids: ["owner"], workflow_run_id: null, orchestration_id: null, execution: null, manual_start: false, created_at: "2026-12-01", finished_at: null, archived_at: null, result_message_id: null, depends_on: [] };
const waiting: RunGlance = { run_id: "r1", name: "Spec", status: "paused", step: "Approve spec", handle: null, visit: 1,
  pause: { kind: "approval", step_id: "approve" }, outcomes: [], holder: "writer", gated: false, round: null, independence: null, decision: null, role: null,
  approval: { approval_id: "a1", step: "Approve spec", instructions: "Check the scope.", request_message_id: "m1",
    artifacts: [{ name: "spec.md", sha256: "1a2b" }], changed: [], removed: [], source_step: "Write spec",
    result_message_id: null } };
const workflow: Workflow = { id: "flow", project_id: "default", name: "Dev: Deliver batch", when_to_use: "", def: { version: 1, start: null, steps: [], start_pos: null, done_pos: null }, created_at: "", updated_at: "" };
function fixture(): OverviewData {
  return { items: [rootItem], tasks: [{ task_id: "root", stage: "deliver_batch", receipts: [] }], deliveries: [{
    link: { root_task_id: "root", title: "Notes feature", task_ids: ["root"], state_path: "/state.json" }, saved: true, owner_session_id: "owner",
    specs: [{ id: "notes", sha256: "hash", requirements: ["R1"], current: true, approved: true, reference: "User approved" }], contexts: {}, head_sha: "a".repeat(40), settled: false, candidate_current: true, publication_requested: false, source_error: null,
  }] };
}
let root: Root, host: HTMLElement, data: OverviewData;
let listener: (event: UiEvent) => void;
let scoped: typeof api;
const onContinue = vi.fn(), onOpen = vi.fn(), onNew = vi.fn(), onWorkflows = vi.fn();
const read = vi.fn(), save = vi.fn();
const buttons = (text: string) => [...host.querySelectorAll("button")].filter(b => b.textContent?.trim() === text);
const click = (node: HTMLElement) => act(async () => node.click());
function render(value = scoped) {
  return act(async () => root.render(<ProjectApiContext.Provider value={value}><ProjectOverview workflows={[workflow]} onBoard={() => {}} onWorkflows={onWorkflows}
    onNew={onNew} onOpenTask={onOpen} onContinue={onContinue} onError={() => {}} /></ProjectApiContext.Provider>));
}
beforeEach(async () => {
  await i18n.changeLanguage("en"); data = fixture();
  onContinue.mockReset(); onOpen.mockReset(); onNew.mockReset(); onWorkflows.mockReset(); read.mockReset().mockImplementation(async () => data); save.mockReset().mockResolvedValue(undefined);
  scoped = { ...api, projectOverview: read, connectDelivery: save, onUiEvent: async fn => { listener = fn; return () => {}; } };
  host = document.createElement("div"); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

describe("project overview interactions", () => {
  it("shows ordinary results and lets existing work continue into planning without a new specification run", async () => {
    data.items[0] = { ...rootItem, state: "finished", outcome: "succeeded", result_message_id: "result" };
    data.tasks[0] = { task_id: "root", stage: null, receipts: [], result: { message_id: "result", body: "The specification is approved.", attachments: [{ name: "specification.md", path: "/spec.md" }] } };
    data.deliveries[0].link.state_path = null; data.deliveries[0].specs = [];
    scoped.receiptRecords = async () => [];
    await render();
    expect(host.querySelector(".delivery-next")?.textContent).toContain("Continue existing work");
    expect(host.querySelector(".delivery-next")?.textContent).not.toContain("Write specifications");
    expect(host.querySelector(".project-roadmap")?.textContent).not.toContain("Not started");
    await click(buttons("View result")[0]);
    expect(host.querySelector(".overview-results")?.textContent).toContain("The specification is approved.");
    expect(buttons("specification.md")).toHaveLength(1);
    const planning = [...host.querySelectorAll("summary")].find(s => s.textContent?.includes("Plan implementation"))!;
    await click(planning);
    await click(buttons("Plan implementation")[0]);
    expect(onContinue).toHaveBeenCalledWith(expect.objectContaining({ untracked: true }), expect.objectContaining({ stage: "break_down_spec" }));
  });
  it("offers planning after approval, expands the evidence and routes the action to the owning delivery", async () => {
    await render();
    expect(host.querySelector(".delivery-next")?.textContent).toContain("Plan implementation");
    const approval = [...host.querySelectorAll("summary")].find(s => s.textContent?.includes("Review & approve"))!;
    await click(approval);
    expect(approval.parentElement?.hasAttribute("open")).toBe(true);
    expect(approval.parentElement?.textContent).toContain("User approved");
    await click(buttons("Plan implementation")[0]);
    expect(onContinue).toHaveBeenCalledWith(expect.objectContaining({ delivery: expect.objectContaining({ owner_session_id: "owner" }) }), expect.objectContaining({ stage: "break_down_spec" }));
  });
  it("coalesces bursts of conversation activity into one refresh", async () => {
    vi.useFakeTimers();
    try {
      await render();
      const before = read.mock.calls.length;
      await act(async () => { for (let i = 0; i < 5; i++) listener({ type: "message_added" } as unknown as UiEvent); });
      expect(read.mock.calls.length).toBe(before);
      await act(async () => { await vi.advanceTimersByTimeAsync(1_500); });
      expect(read.mock.calls.length).toBe(before + 1);
    } finally { vi.useRealTimers(); }
  });
  it("refreshes for its own project's changes and changes that may touch any project, not another project's", async () => {
    vi.useFakeTimers();
    try {
      scoped = { ...scoped, projectId: "shop" };
      await render();
      const before = read.mock.calls.length;
      const hear = (event: UiEvent) => act(async () => { listener(event); await vi.advanceTimersByTimeAsync(1_500); });
      await hear({ type: "work_items_changed", project_id: "other" });
      await hear({ type: "workflow_run_changed", project_id: "other", run_id: "r9", name: "Spec", status: "running", pause: null, step: null, session_ids: [] });
      await hear({ type: "orchestration_changed", project_id: "other", run_id: "o9" });
      await hear({ type: "session_status", project_id: "other", session_id: "s9", bot_id: "b9", status: "working" });
      expect(read.mock.calls.length).toBe(before);
      await hear({ type: "work_items_changed", project_id: "shop" });
      expect(read.mock.calls.length).toBe(before + 1);
      await hear({ type: "workflow_run_changed", project_id: "shop", run_id: "r1", name: "Spec", status: "paused", pause: null, step: null, session_ids: [] });
      expect(read.mock.calls.length).toBe(before + 2);
      await hear({ type: "work_items_changed", project_id: null });
      expect(read.mock.calls.length).toBe(before + 3);
    } finally { vi.useRealTimers(); }
  });
  it("includes a changed specification in attention counts even when no task is waiting", async () => {
    await render();
    data = fixture(); data.deliveries[0].specs[0].current = false; data.deliveries[0].specs[0].approved = false;
    await act(async () => listener({ type: "work_items_changed", project_id: "default" }));
    expect(host.querySelector(".overview-summary .has-attention strong")?.textContent).toBe("1");
    expect(host.querySelector(".overview-attention")?.textContent).toContain("A specification changed");
    expect(host.querySelector(".delivery-next")?.textContent).toContain("Review & approve specifications");
  });
  it("connects existing work without starting or approving it", async () => {
    await render(); await click(buttons("Connected work")[0]);
    const dialog = host.querySelector("dialog")!;
    expect(dialog.open).toBe(true);
    expect(dialog.textContent).toContain("does not start tasks or approve results");
    await act(async () => dialog.querySelector("form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
    expect(save).toHaveBeenCalledWith({ root_task_id: "root", title: "Notes feature", task_ids: ["root"], state_path: "/state.json" });
    expect(onContinue).not.toHaveBeenCalled(); expect(host.querySelector("dialog")).toBeNull();
  });
  it("keeps a registered nested delivery selectable when editing its connection", async () => {
    data.items[0] = { ...rootItem, parent_id: "parent" };
    data.items.push({ ...rootItem, id: "parent", title: "Parent" });
    await render(); await click(buttons("Connected work")[0]);
    expect(host.querySelector<HTMLSelectElement>("dialog select")?.value).toBe("root");
    await act(async () => host.querySelector("dialog form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ root_task_id: "root", task_ids: ["root"] }));
  });
  it("retains readable data on refresh failure and disables dependent actions until retry succeeds", async () => {
    await render(); read.mockRejectedValueOnce(new Error("Offline"));
    await click(host.querySelector<HTMLButtonElement>('[aria-label="Refresh project status"]')!);
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("out of date");
    expect(buttons("Plan implementation")[0].disabled).toBe(true);
    await click(buttons("Retry")[0]); expect(buttons("Plan implementation")[0].disabled).toBe(false);
  });
  it("lets the user approve a waiting run right from the attention list", async () => {
    const approve = vi.fn().mockResolvedValue(undefined);
    scoped.answerApproval = approve;
    data.items.push({ ...rootItem, id: "spec", title: "Write the spec", state: "needs_you", workflow_run_id: "r1", waiting });
    await render();
    const row = [...host.querySelectorAll(".overview-attention .overview-task")].find(r => r.textContent?.includes("Write the spec"))!;
    expect(row.textContent).toContain("Needs your approval: Approve spec");
    expect(row.textContent!.split("Needs your approval")).toHaveLength(2);
    expect(row.textContent).toContain("spec.md");
    expect(row.textContent).toContain("Check the scope.");
    await click([...row.querySelectorAll("button")].find(b => b.textContent === "Approve")!);
    expect(approve).toHaveBeenCalledWith("r1", "a1", "approved", null);
    const tracked = [...host.querySelectorAll(".project-roadmap button")].filter(b => b.textContent === "Approve");
    expect(tracked).toHaveLength(0);
  });
  it("does not let a delayed response leak the prior project's roadmap", async () => {
    let finish!: (data: OverviewData) => void;
    read.mockImplementationOnce(() => new Promise<OverviewData>(resolve => { finish = resolve; }));
    await render();
    const next = { ...scoped, projectOverview: async () => ({ items: [], tasks: [], deliveries: [] }) };
    await render(next);
    await act(async () => finish(data));
    expect(host.textContent).not.toContain("Notes feature");
    expect(host.textContent).toContain("Give your project a clear next step");
  });
});
