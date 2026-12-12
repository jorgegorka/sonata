import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import ReactMarkdown from "react-markdown";
import { ofOtherProject, type Orchestration, type PartsAction } from "../api";
import { useProjectApi } from "../projectContext";
import { useAct } from "./useAct";
import { MessageLink } from "./MessageLink";
import PlanReviewDetails from "./PlanReviewDetails";
import ReceiptDetails from "./ReceiptDetails";
import { opensPrograms } from "../files";

export function usePartsPlans(onError: (error: unknown) => void, selected?: string[]) {
  const ids = selected?.join("\n");
  const api = useProjectApi();
  const [plans, setPlans] = useState<Orchestration[]>([]);
  const errors = useRef(onError); errors.current = onError;
  const refresh = useRef(() => {});
  const reload = useCallback(() => refresh.current(), []);
  useEffect(() => {
    let live = true, reading = false, again = false;
    let stop: (() => void) | undefined;
    const read = async () => {
      if (reading) { again = true; return; }
      reading = true;
      do {
        again = false;
        try {
          const rows = ids === undefined ? await api.listOrchestrations()
            : await Promise.all(ids.split("\n").filter(Boolean).map(id => api.planDetail(id)));
          if (live) setPlans((rows ?? []).filter(r => r.control && (r.status === "active" || r.control.plan_review?.history.length)));
        } catch (e) { if (live) errors.current(e); }
      } while (live && again);
      reading = false;
    };
    refresh.current = () => { void read(); };
    setPlans([]); void read();
    api.onUiEvent(event => {
      if (!ofOtherProject(event, api.projectId) && ["orchestration_changed", "work_items_changed"].includes(event.type)) void read();
    }).then(unlisten => { if (live) stop = unlisten; else unlisten(); }).catch(e => { if (live) errors.current(e); });
    return () => { live = false; stop?.(); };
  }, [api, ids]);
  return { plans, reload };
}

export default function PartsPanel({ run, taskKey, deliveryId, onChanged, onError, showList = true }: {
  showList?: boolean;
  run: Orchestration; taskKey?: string; deliveryId?: string; onChanged: () => void; onError: (e: unknown) => void;
}) {
  const api = useProjectApi(), { t } = useTranslation();
  const { busy, act } = useAct(onError);
  const [comment, setComment] = useState("");
  const control = run.control;
  if (!control) return null;
  const gate = control.plan_review;
  if (run.status !== "active") return !taskKey && gate ? <details className="parts-controls">
    <summary>{t("planReview.history")} · {run.title}</summary>
    <PlanReviewDetails review={gate} tasks={run.tasks} onError={onError} />
  </details> : null;
  const paused = gate && ["blocked", "review_limit_reached"].includes(gate.phase);
  const ready = !gate || gate.phase === "awaiting_approval";
  const next = run.tasks.find(task => task.state !== "succeeded");
  const reviewing = taskKey ? run.tasks.find(task => task.spec.key === taskKey) : next;
  const running = run.tasks.some(task => task.state === "running");
  const approved = gate ? control.approved && gate.phase === "approved" : control.approved || control.legacy;
  const submit = (action: PartsAction) => act(async () => {
    await api.controlParts(run.id, run.revision, action); setComment(""); onChanged();
  });
  const review = (!gate || approved) && reviewing?.state === "awaiting_review" && reviewing.result_message_id;
  // The plan waits on its next task; once that stopped, only the PM can run it again.
  const stopped = approved && !running && reviewing === next && ["cancelled", "failed", "blocked"].includes(next?.state ?? "") ? next : undefined;
  // A task's own card shows only what the PM can do on that task.
  if (taskKey && !stopped && !review) return null;
  return <section className="parts-controls" aria-label={t("parts.title")}>
    {!taskKey && <>
      <h3>{t("parts.title")}</h3>
      {gate && <PlanReviewDetails review={gate} tasks={run.tasks} onError={onError} />}
      {paused && <div className="task-actions">
        <button disabled={busy} onClick={() => submit({ kind: "retry_plan_review" })}>
          {t(gate.phase === "blocked" ? "planReview.retry" : "planReview.another")}
        </button>
        {deliveryId && <button disabled={busy} onClick={() => act(async () => {
          await api.cancelWorkItem(deliveryId); onChanged();
        })}>{t("planReview.cancel")}</button>}
      </div>}
      {(approved || ready) && <p>{t(control.changes_requested ? "parts.revisingPlan" : !approved ? "parts.approvalNeeded" : control.mode === "all" ? "parts.modeAll" : "parts.modeOne")}</p>}
      {control.legacy && <p className="muted">{t("parts.existingHeld")}</p>}
      {showList && <ol className="parts-plan">{run.tasks.map(task => <li key={task.spec.key}>
        <details><summary>{task.spec.title} · {t(task.state === "waiting" ? "work.pending" : task.state === "awaiting_review" ? "parts.awaitingReview" : `orchestration.state.${task.state}`)}</summary>
          <p>{task.spec.instructions}</p>
          <ul>{task.spec.acceptance_criteria.map((criterion, i) => <li key={i}>{criterion}</li>)}</ul>
          {task.spec.depends_on.length > 0 && <p>{t("orchestration.dependencies", { names: task.spec.depends_on.map(key => run.tasks.find(part => part.spec.key === key)?.spec.title ?? key).join(", ") })}</p>}
          {task.result && <ReactMarkdown components={{ a: MessageLink }}>{task.result}</ReactMarkdown>}
        </details>
      </li>)}</ol>}
      {next && (approved || ready) && <p>{t("parts.next", { title: next.spec.title })}</p>}
      {!approved && ready && <div className="task-actions"><button disabled={busy || running || control.changes_requested} onClick={() => submit({ kind: "approve_plan" })}>{t("parts.approvePlan")}</button></div>}
      {approved && next?.state === "waiting" && !running && <div className="task-actions">
        <button disabled={busy} onClick={() => submit({ kind: "start", mode: "one" })}>{t("parts.startOne")}</button>
        <button disabled={busy} onClick={() => submit({ kind: "start", mode: "all" })}>{t("parts.startAll")}</button>
      </div>}
      {running && <div className="task-actions">
        {control.mode === "all" ? <button disabled={busy} onClick={() => submit({ kind: "pause" })}>{t("parts.pause")}</button>
          : <button disabled={busy || !approved} onClick={() => submit({ kind: "start", mode: "all" })}>{t("parts.startAll")}</button>}
      </div>}
    </>}
    {stopped && <>
      <p role="status">{t("parts.stopped", { title: stopped.spec.title })}</p>
      <div className="task-actions"><button disabled={busy} onClick={() => submit({ kind: "start", mode: "one" })}>{t("parts.runAgain")}</button></div>
    </>}
    {review && <>
      <p role="status">{t("parts.reviewNeeded", { title: reviewing.spec.title })}</p>
      {run.unreviewed_tasks?.includes(reviewing.spec.key) && <p>{t("parts.unreviewed")}</p>}
      {reviewing.result && <div className="markdown"><ReactMarkdown components={{ a: MessageLink }}>{reviewing.result}</ReactMarkdown></div>}
      <ReceiptDetails receipts={reviewing.receipts} messageId={review} onError={onError} />
      {reviewing.attachments.length > 0 && <ul className="attachments">{reviewing.attachments.map((file, i) => <li key={file.path} className="attachment">
        <span className="attachment-name">{file.name}</span>
        <button disabled={busy} onClick={() => act(() => api.openAttachment(review, i, opensPrograms(file.name)))}>{t(opensPrograms(file.name) ? "message.reveal" : "message.open")}</button>
      </li>)}</ul>}
      <button disabled={busy || running || !run.approvable_tasks?.includes(reviewing.spec.key)} onClick={() => submit({ kind: "approve_task", task: reviewing.spec.key, result_message_id: review })}>{t("parts.approveTask")}</button>
      <p className="muted">{t("parts.approvalDoesNotStart")}</p>
    </>}
    {((!taskKey && !running && (gate ? (ready || paused || approved && !!next && !review) : !approved)) || review) && <div className="parts-feedback">
      <label>{t("parts.feedback")}<textarea value={comment} onChange={event => setComment(event.target.value)} /></label>
      <button disabled={busy || running || !comment.trim()} onClick={() => submit(review
        ? { kind: "revise_task", task: reviewing!.spec.key, result_message_id: review, comment }
        : { kind: "revise_plan", comment })}>{t("parts.requestChanges")}</button>
    </div>}
  </section>;
}
