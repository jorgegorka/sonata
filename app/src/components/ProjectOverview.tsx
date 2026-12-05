import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { DeliveryProgress, WorkItem, Workflow } from "../api";
import { useProject, useProjectApi } from "../projectContext";
import { deliveryView, needsAttention, phaseOf, type DeliveryView, type PhaseProgress } from "../projectProgress";
import { errorMessage } from "../errors";
import { opensPrograms } from "../files";
import { pauseText } from "../workflows";
import { useProjectOverview } from "./useProjectOverview";
import { Button, Icon, PageHeader } from "./ui";
import ConnectDelivery from "./ConnectDelivery";
import WorkItemReceipts from "./WorkItemReceipts";
import WorkflowPause from "./WorkflowPause";

interface Props {
  workflows: Workflow[];
  onBoard: () => void;
  onWorkflows: () => void;
  onNew: () => void;
  onOpenTask: (item: WorkItem) => void;
  onContinue: (view: DeliveryView, phase: PhaseProgress | null) => void;
  onError: (e: unknown) => void;
}

export default function ProjectOverview({ workflows, onBoard, onWorkflows, onNew, onOpenTask, onContinue, onError }: Props) {
  const { t } = useTranslation(); const project = useProject(); const api = useProjectApi();
  const { data, error, refreshing, reload } = useProjectOverview();
  const [selected, setSelected] = useState<string | null>(null);
  const [connect, setConnect] = useState<DeliveryProgress | "new" | null>(null);
  const [result, setResult] = useState<WorkItem | null>(null);
  const views = useMemo(() => data?.deliveries.map(d => deliveryView(d, data)) ?? [], [data]);
  const active = views.find(v => v.delivery.link.root_task_id === selected) ?? views.find(v => !v.complete) ?? views[0];
  const items = data?.items ?? [];
  const resultRecord = data?.tasks.find(task => task.task_id === result?.id)?.result;
  const existingWork = active?.items.filter(w => !phaseOf(active.records.find(r => r.task_id === w.id)?.stage ?? null)) ?? [];
  const tracked = new Set(views.flatMap(v => v.items.map(w => w.id)));
  const attention = [...new Map([...views.flatMap(v => v.attention), ...items.filter(w => !tracked.has(w.id) && needsAttention(w))].filter(w => !w.archived_at).map(w => [w.id, w])).values()];
  const phaseAlerts = views.filter(v => v.current?.status === "needs_attention" && !v.current.tasks.some(w => attention.some(a => a.id === w.id)));
  const attentionCount = attention.length + phaseAlerts.length;
  const installed = workflows.some(w => w.name === "Dev: Deliver batch");
  const taskStatus = (item: WorkItem) => item.waiting?.pause ? pauseText(item.waiting, t)
    : item.execution?.state === "awaiting_review" ? t("overview.reason.awaitingReview")
    : item.outcome && ["failed", "blocked", "cancelled"].includes(item.outcome) ? t(`orchestration.state.${item.outcome}`)
    : t(`overview.taskStatus.${item.state}`);
  const taskRow = (item: WorkItem, resolve = false) => <li key={item.id} className="overview-task">
    <div><button className="link-button" onClick={() => onOpenTask(item)}>{item.title}</button><span className="muted">{taskStatus(item)}</span>
      {item.depends_on.length > 0 && <small className="muted">{t("overview.dependsOn", { tasks: item.depends_on.map(id => items.find(w => w.id === id)?.title ?? id).join(", ") })}</small>}
      {item.execution?.review && <p className="muted">{item.execution.review}</p>}
      {/* A run that waits for the user is resolved right here, as on its card. */}
      {resolve && item.waiting?.pause && <WorkflowPause key={item.waiting.run_id} glance={item.waiting} onError={onError} headline={false} />}
    </div>{item.result_message_id && <Button variant="ghost" onClick={() => setResult(item)}>{t("overview.viewResult")}</Button>}
  </li>;
  return <section className="page project-overview">
    <PageHeader title={t("overview.title")} description={t("overview.intro", { project: project?.name ?? "" })} actions={<>
      <Button variant="ghost" onClick={reload} disabled={refreshing} aria-label={t("overview.refresh")}><Icon name="reload" /></Button>
      <Button onClick={onBoard}><Icon name="board" />{t("overview.openBoard")}</Button>
      <Button variant="primary" onClick={installed ? onNew : onWorkflows}><Icon name="plus" />{t(installed ? "overview.newDelivery" : "overview.setup")}</Button>
    </>} />
    {error != null && <div className="error" role="alert">{t("overview.loadFailed")} {errorMessage(t, error)} <button onClick={reload}>{t("work.retry")}</button></div>}
    {!data && error == null && <p role="status">{t("overview.loading")}</p>}
    {data && <>
      <div className="overview-summary" aria-label={t("overview.summary")}>
        <div><strong>{views.filter(v => !v.complete).length}</strong><span>{t("overview.activeDeliveries")}</span></div>
        <div><strong>{items.filter(w => w.state === "working" && !w.parent_id).length}</strong><span>{t("overview.inProgress")}</span></div>
        <div className={attentionCount ? "has-attention" : ""}><strong>{attentionCount}</strong><span>{t("overview.needsAttention")}</span></div>
        <div><strong>{items.filter(w => w.state === "pending").length}</strong><span>{t("overview.pendingWork")}</span></div>
      </div>
      <div className="overview-layout">
        <div className="overview-deliveries">
          <div className="overview-section-heading"><h2>{t("overview.deliveries")}</h2><Button variant="ghost" disabled={!items.some(w => !w.parent_id)} onClick={() => setConnect("new")}>{t("overview.connect")}</Button></div>
          {views.length > 1 && <div className="delivery-selector"><label htmlFor="delivery-select">{t("overview.chooseDelivery")}</label><select id="delivery-select" value={active?.delivery.link.root_task_id ?? ""} onChange={e => { setSelected(e.target.value); setResult(null); }}>
            {views.map(v => <option key={v.delivery.link.root_task_id} value={v.delivery.link.root_task_id}>{v.delivery.link.title} · {t(v.complete ? "overview.status.complete" : v.untracked ? "overview.continueExisting" : `overview.phase.${v.current?.stage ?? "define_spec"}.title`)}</option>)}
          </select></div>}
          {!active ? <div className="overview-empty"><Icon name="workflow" /><h2>{t("overview.emptyTitle")}</h2><p>{t("overview.emptyHint")}</p><Button variant="primary" onClick={installed ? onNew : onWorkflows}>{t(installed ? "overview.newDelivery" : "overview.setup")}</Button></div> : <>
            <div className={`delivery-next ${active.untracked ? "untracked" : active.current?.status ?? "complete"}`}>
              <div className="overview-eyebrow">{t(active.complete ? "overview.deliveryComplete" : "overview.nextStep")}</div>
              <h2>{active.delivery.link.title}</h2>
              <h3>{t(active.complete ? "overview.completeTitle" : active.untracked ? "overview.continueExisting" : `overview.phase.${active.current?.stage}.title`)}</h3>
              <p>{t(active.complete ? "overview.completeHint" : active.untracked ? "overview.existingHint" : active.current?.reason === "ready" ? `overview.phase.${active.current.stage}.hint` : `overview.reason.${active.current?.reason}`)}</p>
              <div className="actions start">
                {!active.complete && <Button variant="primary" disabled={error != null} onClick={() => onContinue(active, active.current)}><Icon name="forward" />{t(active.untracked ? "overview.continueExisting" : active.current?.status === "working" ? "overview.openDelivery" : active.current?.status === "needs_attention" ? "overview.resolve" : `overview.phase.${active.current?.stage}.action`)}</Button>}
                <Button variant="ghost" onClick={() => setConnect(active.delivery)}>{t("overview.connections")}</Button>
              </div>
              {!active.delivery.link.state_path && !active.untracked && <p className="overview-note muted">{t("overview.unconnected")}</p>}
            </div>
            {existingWork.length > 0 && <details open={active.untracked} className="overview-existing"><summary>{t("overview.existingWork")}</summary>
              <ul className="overview-task-list">{existingWork.map(item => taskRow(item))}</ul>
            </details>}
            <ol className="project-roadmap" aria-label={t("overview.roadmap")}>
              {active.phases.map((phase, index) => <li key={phase.stage} className={`roadmap-phase ${phase.status}`} aria-current={active.current?.stage === phase.stage ? "step" : undefined}>
                <span className="roadmap-marker" aria-hidden="true">{phase.status === "complete" ? "✓" : index + 1}</span>
                <details>
                  <summary><span className="roadmap-label"><strong>{t(`overview.phase.${phase.stage}.title`)}</strong>{phase.optional && <small>{t("overview.optional")}</small>}</span><span className={`phase-badge ${phase.status}`}>{t(`overview.status.${phase.status}`)}</span></summary>
                  <div className="roadmap-detail"><p className="muted">{t(`overview.phase.${phase.stage}.hint`)}</p><p>{t(`overview.reason.${phase.reason}`)}</p>
                    {phase.stage === "review_spec" && active.delivery.specs.length > 0 && <ul className="overview-specs">{active.delivery.specs.map(spec => <li key={spec.id}><strong>{spec.id}</strong> · {t(spec.approved ? "overview.specApproved" : spec.current ? "overview.specUnapproved" : "overview.specChanged")}{spec.reference && <p className="muted">{spec.reference}</p>}</li>)}</ul>}
                    {phase.tasks.length > 0 && <ul className="overview-task-list">{phase.tasks.map(item => taskRow(item))}</ul>}
                    {["ready", "needs_attention", "untracked"].includes(phase.status) && <Button disabled={error != null} onClick={() => onContinue(active, phase)}>{t(phase.status === "needs_attention" ? "overview.resolve" : `overview.phase.${phase.stage}.action`)}</Button>}
                  </div>
                </details>
              </li>)}
            </ol>
          </>}
        </div>
        <aside className="overview-attention">
          <h2>{t("overview.needsAttention")}</h2>
          {phaseAlerts.length > 0 && <ul className="overview-task-list">{phaseAlerts.map(v => <li key={v.delivery.link.root_task_id} className="overview-task"><div><strong>{v.delivery.link.title}</strong><p>{t(`overview.reason.${v.current!.reason}`)}</p><Button disabled={error != null} onClick={() => onContinue(v, v.current)}>{t("overview.resolve")}</Button></div></li>)}</ul>}
          {attention.length > 0 && <ul className="overview-task-list">{attention.map(item => taskRow(item, true))}</ul>}
          {!attentionCount && <p className="muted">{t("overview.noAttention")}</p>}
          <h2>{t("overview.pendingWork")}</h2>
          {items.some(w => w.state === "pending") ? <ul className="overview-task-list">{items.filter(w => w.state === "pending").map(item => taskRow(item))}</ul> : <p className="muted">{t("overview.noPending")}</p>}
          <p className="overview-note muted">{t("overview.progressHint")}</p>
        </aside>
      </div>
      {result && <section className="overview-results"><div className="overview-section-heading"><h2>{result.title}</h2><Button onClick={() => setResult(null)}>{t("board.close")}</Button></div>
        {(resultRecord?.body || result.execution?.result) && <p className="work-instructions">{resultRecord?.body || result.execution?.result}</p>}
        {resultRecord?.attachments.map((file, index) => <Button key={index} variant="ghost" onClick={() => void api.openAttachment(resultRecord.message_id, index, opensPrograms(file.name)).catch(onError)}><Icon name="attach" />{file.name}</Button>)}
        <WorkItemReceipts key={result.result_message_id} item={result} items={items} onError={onError} />
        <Button onClick={() => onOpenTask(result)}>{t("overview.openConversation")}</Button>
      </section>}
      {connect && <ConnectDelivery overview={data} delivery={connect === "new" ? undefined : connect} onClose={() => setConnect(null)} onSaved={() => { setConnect(null); reload(); }} />}
    </>}
  </section>;
}
