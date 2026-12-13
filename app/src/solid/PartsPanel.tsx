import { createEffect, onSettled } from "solid-js";
import { createRead, subscribe } from "./resources";
import { createSignal } from "solid-js";
import { t } from "./i18n";
import { Markdown } from "./Markdown";
import { type Orchestration, type PartsAction } from "../api";
import { useProjectApi } from "./context";
import { createAction } from "./actions";

import PlanReviewDetails from "./PlanReviewDetails";
import ReceiptDetails from "./ReceiptDetails";
import { opensPrograms } from "../files";

export function usePartsPlans(onError: (error: unknown) => void, selected?: () => string[] | undefined) {
  const api = useProjectApi();
  const [plans, setPlans] = createSignal<Orchestration[]>([]);
  const { refresh: reload } = createRead(
    () => {
      const ids = selected?.();
      return ids ? Promise.all(ids.map((id) => api.planDetail(id))) : api.listOrchestrations();
    },
    (rows) =>
      setPlans(
        (rows ?? []).filter((r) => r.control && (r.status === "active" || r.control.plan_review?.history.length)),
      ),
    onError,
  );
  createEffect(
    () => JSON.stringify(selected?.()),
    () => {
      void reload();
    },
  );
  onSettled(() => {
    return subscribe(
      api.onUiEvent,
      (event) => {
        if (event.type === "orchestration_changed" || event.type === "work_items_changed") void reload();
      },
      onError,
    );
  });
  return { plans, reload };
}

export default function PartsPanel(props: {
  showList?: boolean;
  run: Orchestration;
  taskKey?: string;
  deliveryId?: string;
  onChanged: () => void;
  onError: (e: unknown) => void;
}) {
  const api = useProjectApi();
  const { busy, act } = createAction(props.onError);
  const [comment, setComment] = createSignal("");
  const control = props.run.control;
  if (!control) return null;
  const gate = control.plan_review;
  if (props.run.status !== "active")
    return !props.taskKey && gate ? (
      <details class="parts-controls">
        <summary>
          {t("planReview.history")} · {props.run.title}
        </summary>
        <PlanReviewDetails review={gate} tasks={props.run.tasks} onError={props.onError} />
      </details>
    ) : null;
  const paused = gate && ["blocked", "review_limit_reached"].includes(gate.phase);
  const ready = !gate || gate.phase === "awaiting_approval";
  const next = props.run.tasks.find((task) => task.state !== "succeeded");
  const reviewing = props.taskKey ? props.run.tasks.find((task) => task.spec.key === props.taskKey) : next;
  const running = props.run.tasks.some((task) => task.state === "running");
  const approved = gate ? control.approved && gate.phase === "approved" : control.approved || control.legacy;
  const submit = (action: PartsAction) =>
    act(async () => {
      await api.controlParts(props.run.id, props.run.revision, action);
      setComment("");
      props.onChanged();
    });
  const review = (!gate || approved) && reviewing?.state === "awaiting_review" && reviewing.result_message_id;
  // The plan waits on its next task; once that stopped, only the PM can run it again.
  const stopped =
    approved && !running && reviewing === next && ["cancelled", "failed", "blocked"].includes(next?.state ?? "")
      ? next
      : undefined;
  // A task's own card shows only what the PM can do on that task.
  if (props.taskKey && !stopped && !review) return null;
  return (
    <section class="parts-controls" aria-label={t("parts.title")}>
      {!props.taskKey && (
        <>
          <h3>{t("parts.title")}</h3>
          {gate && <PlanReviewDetails review={gate} tasks={props.run.tasks} onError={props.onError} />}
          {paused && (
            <div class="task-actions">
              <button disabled={busy()} onClick={() => submit({ kind: "retry_plan_review" })}>
                {t(gate.phase === "blocked" ? "planReview.retry" : "planReview.another")}
              </button>
              {props.deliveryId && (
                <button
                  disabled={busy()}
                  onClick={() =>
                    act(async () => {
                      await api.cancelWorkItem(props.deliveryId!);
                      props.onChanged();
                    })
                  }
                >
                  {t("planReview.cancel")}
                </button>
              )}
            </div>
          )}
          {(approved || ready) && (
            <p>
              {t(
                control.changes_requested
                  ? "parts.revisingPlan"
                  : !approved
                    ? "parts.approvalNeeded"
                    : control.mode === "all"
                      ? "parts.modeAll"
                      : "parts.modeOne",
              )}
            </p>
          )}
          {control.legacy && <p class="muted">{t("parts.existingHeld")}</p>}
          {(props.showList ?? true) && (
            <ol class="parts-plan">
              {props.run.tasks.map((task) => (
                <li>
                  <details>
                    <summary>
                      {task.spec.title} ·{" "}
                      {t(
                        task.state === "waiting"
                          ? "work.pending"
                          : task.state === "awaiting_review"
                            ? "parts.awaitingReview"
                            : `orchestration.state.${task.state}`,
                      )}
                    </summary>
                    <p>{task.spec.instructions}</p>
                    <ul>
                      {task.spec.acceptance_criteria.map((criterion) => (
                        <li>{criterion}</li>
                      ))}
                    </ul>
                    {task.spec.depends_on.length > 0 && (
                      <p>
                        {t("orchestration.dependencies", {
                          names: task.spec.depends_on
                            .map((key) => props.run.tasks.find((part) => part.spec.key === key)?.spec.title ?? key)
                            .join(", "),
                        })}
                      </p>
                    )}
                    {task.result && <Markdown surface="parts" text={task.result} />}
                  </details>
                </li>
              ))}
            </ol>
          )}
          {next && (approved || ready) && <p>{t("parts.next", { title: next.spec.title })}</p>}
          {!approved && ready && (
            <div class="task-actions">
              <button
                disabled={busy() || running || control.changes_requested}
                onClick={() => submit({ kind: "approve_plan" })}
              >
                {t("parts.approvePlan")}
              </button>
            </div>
          )}
          {approved && next?.state === "waiting" && !running && (
            <div class="task-actions">
              <button disabled={busy()} onClick={() => submit({ kind: "start", mode: "one" })}>
                {t("parts.startOne")}
              </button>
              <button disabled={busy()} onClick={() => submit({ kind: "start", mode: "all" })}>
                {t("parts.startAll")}
              </button>
            </div>
          )}
          {running && (
            <div class="task-actions">
              {control.mode === "all" ? (
                <button disabled={busy()} onClick={() => submit({ kind: "pause" })}>
                  {t("parts.pause")}
                </button>
              ) : (
                <button disabled={busy() || !approved} onClick={() => submit({ kind: "start", mode: "all" })}>
                  {t("parts.startAll")}
                </button>
              )}
            </div>
          )}
        </>
      )}
      {stopped && (
        <>
          <p role="status">{t("parts.stopped", { title: stopped.spec.title })}</p>
          <div class="task-actions">
            <button disabled={busy()} onClick={() => submit({ kind: "start", mode: "one" })}>
              {t("parts.runAgain")}
            </button>
          </div>
        </>
      )}
      {review && (
        <>
          <p role="status">{t("parts.reviewNeeded", { title: reviewing.spec.title })}</p>
          {props.run.unreviewed_tasks?.includes(reviewing.spec.key) && <p>{t("parts.unreviewed")}</p>}
          {reviewing.result && (
            <div class="markdown">
              <Markdown surface="parts" text={reviewing.result} />
            </div>
          )}
          <ReceiptDetails receipts={reviewing.receipts} messageId={review} onError={props.onError} />
          {reviewing.attachments.length > 0 && (
            <ul class="attachments">
              {reviewing.attachments.map((file, i) => (
                <li class="attachment">
                  <span class="attachment-name">{file.name}</span>
                  <button
                    disabled={busy()}
                    onClick={() => act(() => api.openAttachment(review, i, opensPrograms(file.name)))}
                  >
                    {t(opensPrograms(file.name) ? "message.reveal" : "message.open")}
                  </button>
                </li>
              ))}
            </ul>
          )}
          <button
            disabled={busy() || running || !props.run.approvable_tasks?.includes(reviewing.spec.key)}
            onClick={() => submit({ kind: "approve_task", task: reviewing.spec.key, result_message_id: review })}
          >
            {t("parts.approveTask")}
          </button>
          <p class="muted">{t("parts.approvalDoesNotStart")}</p>
        </>
      )}
      {((!props.taskKey && !running && (gate ? ready || paused || (approved && !!next && !review) : !approved)) ||
        review) && (
        <div class="parts-feedback">
          <label>
            {t("parts.feedback")}
            <textarea value={comment()} onInput={(event) => setComment(event.target.value)} />
          </label>
          <button
            disabled={busy() || running || !comment().trim()}
            onClick={() =>
              submit(
                review
                  ? { kind: "revise_task", task: reviewing!.spec.key, result_message_id: review, comment: comment() }
                  : { kind: "revise_plan", comment: comment() },
              )
            }
          >
            {t("parts.requestChanges")}
          </button>
        </div>
      )}
    </section>
  );
}
