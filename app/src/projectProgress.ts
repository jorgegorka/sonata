import type { DeliveryProgress, DevelopmentTask, ProjectOverview, ReceiptStage, WorkItem } from "./api";

export const ROADMAP = ["define_spec", "review_spec", "break_down_spec", "implement_change", "review_change", "verify_completion", "prepare_pr"] as const;
export type Phase = typeof ROADMAP[number];
export type PhaseStatus = "not_started" | "ready" | "working" | "needs_attention" | "complete" | "not_used";
export interface PhaseProgress { stage: Phase; status: PhaseStatus; reason: string; tasks: WorkItem[]; optional: boolean }
export interface DeliveryView { delivery: DeliveryProgress; phases: PhaseProgress[]; current: PhaseProgress | null; items: WorkItem[]; records: DevelopmentTask[]; attention: WorkItem[]; complete: boolean }

const unsuccessful = (item: WorkItem) => ["failed", "blocked", "cancelled"].includes(item.outcome ?? item.execution?.state ?? "");
export const needsAttention = (item: WorkItem) => item.state === "needs_you" || item.execution?.state === "awaiting_review" || unsuccessful(item);

/** Use the latest attempt within each stable scope. Earlier failed rounds remain in history. */
function latestAttempts(items: WorkItem[], records: Map<string, DevelopmentTask>, delivery: DeliveryProgress): WorkItem[] {
  const scopes = new Map<string, WorkItem>();
  for (const item of [...items].sort((a,b) => a.created_at.localeCompare(b.created_at) || a.id.localeCompare(b.id))) {
    const receipt = records.get(item.id)?.receipts.slice(-1)[0];
    const context = delivery.contexts[item.id];
    const stage = records.get(item.id)?.stage;
    const specs = receipt?.report.specs.map(s => s.id).sort().join(",");
    const scope = context?.scope_key ?? receipt?.report.scope_key ?? context?.root_key
      ?? ((stage === "define_spec" || stage === "break_down_spec") && specs ? specs : item.id);
    scopes.set(scope, item);
  }
  return [...scopes.values()];
}

function resultStatus(items: WorkItem[], records: Map<string, DevelopmentTask>): Pick<PhaseProgress, "status" | "reason"> {
  if (!items.length) return { status: "not_started", reason: "notStarted" };
  if (items.some(w => w.state === "needs_you")) return { status: "needs_attention", reason: "needsYou" };
  if (items.some(w => w.execution?.state === "awaiting_review")) return { status: "needs_attention", reason: "awaitingReview" };
  if (items.some(unsuccessful)) return { status: "needs_attention", reason: "blocked" };
  if (items.some(w => w.state === "working")) return { status: "working", reason: "running" };
  if (items.some(w => w.state === "pending")) return { status: "ready", reason: "pending" };
  const receipts = items.map(w => records.get(w.id)?.receipts.slice(-1)[0]);
  if (receipts.some(r => !r)) return { status: "needs_attention", reason: "missingEvidence" };
  if (receipts.some(r => r?.report.verdict !== "passed")) return { status: "needs_attention", reason: "changesNeeded" };
  if (items.some(w => w.execution && w.execution.state !== "succeeded")) return { status: "needs_attention", reason: "awaitingReview" };
  return { status: "complete", reason: "completed" };
}

export function deliveryView(delivery: DeliveryProgress, overview: ProjectOverview): DeliveryView {
  const items = overview.items.filter(w => delivery.link.task_ids.includes(w.id));
  const records = new Map(overview.tasks.map(t => [t.task_id, t]));
  const phases = ROADMAP.map((stage): PhaseProgress => {
    const tasks = items.filter(w => records.get(w.id)?.stage === stage);
    return { stage, tasks, optional: stage === "break_down_spec" || stage === "prepare_pr", ...resultStatus(latestAttempts(tasks, records, delivery), records) };
  });
  const [define, review, plan, implement, codeReview, verify, prepare] = phases;
  const approved = delivery.specs.length > 0 && delivery.specs.every(s => s.current && s.approved);
  const changed = delivery.specs.some(s => !s.current);
  if (approved && ![define, review].some(p => p.status === "working" || p.status === "needs_attention" && !["missingEvidence", "approval"].includes(p.reason))) {
    define.status = "complete"; define.reason = "approved";
    review.status = "complete"; review.reason = "approved";
  } else if (approved && review.status === "complete") {
    review.reason = "approved";
  } else if (review.status === "complete") {
    review.status = "needs_attention"; review.reason = "approval";
  }
  if (changed) { review.status = "needs_attention"; review.reason = "changedSpec"; }
  if (!plan.tasks.length && implement.tasks.length) { plan.status = "not_used"; plan.reason = "planningUnused"; }
  if (!prepare.tasks.length && !delivery.publication_requested) { prepare.status = "not_used"; prepare.reason = "localOnly"; }
  if (codeReview.status === "complete") {
    const implementations = latestAttempts(implement.tasks, records, delivery);
    const reviews = latestAttempts(codeReview.tasks, records, delivery);
    const unreviewed = implementations.some(item => {
      const key = delivery.contexts[item.id]?.root_key;
      if (!key) return false; // Legacy work has no reliable per-task scope mapping.
      return !reviews.some(review => records.get(review.id)?.receipts.slice(-1)[0]?.report.scope_key?.endsWith(`:task:${key}`) && review.created_at >= item.created_at);
    });
    if (unreviewed) { codeReview.status = "needs_attention"; codeReview.reason = "unreviewedChanges"; }
  }
  if (verify.status === "complete") {
    const latest = latestAttempts(verify.tasks, records, delivery);
    const current = approved && delivery.candidate_current && latest.every(w => {
      const receipt = records.get(w.id)?.receipts.slice(-1)[0];
      return receipt?.report.candidate.head_sha === delivery.head_sha && !receipt?.report.candidate.dirty
        && receipt.report.specs.length === delivery.specs.length
        && delivery.specs.every(spec => {
          const reference = receipt.report.specs.find(s => s.id === spec.id);
          return reference && receipt.artifacts.some(a => a.reference === reference.file && a.attachment.sha256 === spec.sha256)
            && spec.requirements.length > 0 && spec.requirements.every(id => receipt.report.coverage.some(c => c.spec_id === spec.id && c.requirement_id === id && c.status === "passed"));
        });
    });
    if (!current) { verify.status = "needs_attention"; verify.reason = "candidateChanged"; }
  }
  const qa = latestAttempts(items.filter(w => records.get(w.id)?.stage === "qa_probe"), records, delivery);
  if (qa.length && resultStatus(qa, records).status !== "complete" && implement.status !== "working") {
    implement.status = "needs_attention"; implement.reason = "blocked";
  }
  let canStart = true;
  for (const phase of phases) {
    if (phase.status === "not_started" && canStart) { phase.status = "ready"; phase.reason = "ready"; }
    // Recorded progress remains visible even when an earlier approval needs refreshing.
    if (!["complete", "not_used"].includes(phase.status)) canStart = false;
  }
  if (delivery.source_error) {
    const phase = phases.find(p => p.status !== "complete" && p.status !== "not_used") ?? verify;
    phase.status = "needs_attention"; phase.reason = "sourceUnavailable";
  }
  const relevant = new Set(phases.flatMap(p => latestAttempts(p.tasks, records, delivery).map(w => w.id)));
  const attention = items.filter(w => needsAttention(w) && (relevant.has(w.id) || !phaseOf(records.get(w.id)?.stage ?? null)));
  if (phases.every(p => ["complete", "not_used"].includes(p.status))) {
    const unresolved = attention[0] ?? items.find(w => (w.state === "working" || w.state === "pending") && (relevant.has(w.id) || !phaseOf(records.get(w.id)?.stage ?? null)));
    if (unresolved) {
      verify.status = needsAttention(unresolved) ? "needs_attention" : "working";
      verify.reason = needsAttention(unresolved) ? "needsYou" : "running";
    }
  }
  const current = phases.find(p => p.status === "needs_attention") ?? phases.find(p => p.status === "working")
    ?? phases.find(p => p.status === "ready") ?? phases.find(p => p.status === "not_started") ?? null;
  return { delivery, phases, current, items, records: overview.tasks.filter(t => delivery.link.task_ids.includes(t.task_id)), attention, complete: phases.every(p => ["complete", "not_used"].includes(p.status)) };
}

export function phaseOf(stage: ReceiptStage | null): Phase | null { return ROADMAP.includes(stage as Phase) ? stage as Phase : null; }
