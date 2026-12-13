import { Fragment, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { MessageLink } from "./MessageLink";
import { useProjectApi } from "../projectContext";
import type { RecordedReceipt, ReceiptArtifactState, ReceiptCandidate, Orchestration, OrchestrationTaskState } from "../api";
import { opensPrograms } from "../files";

export type Decision = { state?: OrchestrationTaskState; review: string | null; topLevel?: boolean };
export function receiptDecisions(run: Orchestration): Record<string, Decision> {
  const decisions: Record<string, Decision> = {};
  const receipts = [...(run.final_receipts ?? []), ...run.tasks.flatMap((t) => t.receipts ?? [])];
  for (const receipt of receipts) {
    const task = run.tasks.find((task) => task.session_id === receipt.session_id || run.executions?.some((e) => e.spec.key === task.spec.key && e.session_ids.includes(receipt.session_id)));
    if (task?.receipts?.some((r) => r.id === receipt.id)) decisions[receipt.id] = { state: task.state, review: task.review };
  }
  return decisions;
}

export default function ReceiptDetails({ receipts = [], messageId, decisions, onError }: {
  receipts?: RecordedReceipt[]; messageId?: string | null; decisions?: Record<string, Decision>; onError: (error: unknown) => void;
}) {
  const { t, i18n } = useTranslation();
  const api = useProjectApi();
  const [expanded, setExpanded] = useState(false);
  const [states, setStates] = useState<ReceiptArtifactState[] | null>(null);
  const errorRef = useRef(onError);
  errorRef.current = onError;
  useEffect(() => {
    let live = true;
    setStates(null);
    if (expanded && messageId) api.receiptArtifacts(messageId).then((value) => {
      if (live) setStates(value);
    }).catch((error: unknown) => { if (live) errorRef.current(error); });
    return () => { live = false; };
  }, [expanded, messageId, api]);
  if (!receipts.length) return <p className="muted receipt-missing">{t("receipt.missing")}</p>;
  const code = (candidate: ReceiptCandidate, dirty: string) => <>
    {(["repository", "worktree", "branch", "base_sha", "head_sha"] as const).map((key) => <Fragment key={key}><dt>{t(`receipt.${key}`)}</dt><dd><code>{candidate[key]}</code></dd></Fragment>)}
    <dt>{t("receipt.workingTree")}</dt><dd>{dirty}</dd>
  </>;
  const scope = (key: string | null | undefined, round: number | null | undefined) => key && <><dt>{t("receipt.scope")}</dt><dd>{key} {round != null && t("receipt.round", { n: round })}</dd></>;
  return <details className="receipt-details" onToggle={(event) => setExpanded(event.currentTarget.open)}>
    <summary>{t("receipt.title", { count: receipts.length })}</summary>
    <p className="muted">{t("receipt.explanation")}</p>
    {receipts.map((record) => {
      const r = record.report;
      const stamp = record.stamp;
      const reported = r.candidate ? code(r.candidate, t(r.candidate.dirty ? "receipt.dirty" : "receipt.clean")) : null;
      const evidence = (references: string[]) => <ul className="receipt-evidence">{[...new Set(references)].map((reference) => {
        const index = record.artifacts.findIndex((a) => a.reference === reference);
        const artifact = record.artifacts[index];
        const available = states?.find((s) => s.receipt_id === record.id && s.index === index)?.available;
        if (!artifact && /^https?:\/\//.test(reference)) return <li key={reference}>
          <MessageLink href={reference}>{reference}</MessageLink>
          <span className="muted"> · {t("receipt.external")}</span>
        </li>;
        if (!artifact) return <li key={reference}>{reference} · {t("receipt.unattached")}</li>;
        return <li key={reference}>
          <span>{artifact.attachment.name}</span>
          <code className="receipt-path">{artifact.attachment.path}</code>
          <span className="muted">{artifact.attachment.sha256 ? t("receipt.hash") : t("receipt.unverified")}</span>
          {artifact.attachment.sha256 && <code className="receipt-hash">{artifact.attachment.sha256}</code>}
          {available === false ? <strong>{t("receipt.unavailable")}</strong> : messageId && <span className="receipt-actions">
            {!opensPrograms(artifact.attachment.name) && <button aria-label={`${t("message.open")} ${artifact.attachment.name}`} onClick={() => void api.openReceiptArtifact(messageId, record.id, index, false).catch(onError)}>{t("message.open")}</button>}
            <button aria-label={`${t("message.reveal")} ${artifact.attachment.name}`} onClick={() => void api.openReceiptArtifact(messageId, record.id, index, true).catch(onError)}>{t("message.reveal")}</button>
          </span>}
        </li>;
      })}</ul>;
      // Sonata accepted these only because its setup check saw them fail before the change.
      const failedBefore = r.verdict === "passed" ? [...new Set(r.checks.filter((c) => c.status === "failed_before").map((c) => c.name))] : [];
      return <section className="receipt-record" key={record.id} aria-label={`${t(`receipt.stage.${r.stage}`)} · ${record.id}`}>
        <h4>{t(`receipt.stage.${r.stage}`)} <span className={`receipt-verdict ${r.verdict}`} ><span className="sr-only">{t("receipt.reportedVerdict", { verdict: t(`receipt.status.${r.verdict}`) })}</span><span aria-hidden="true">{t(`receipt.status.${r.verdict}`)}</span></span></h4>
        {failedBefore.length > 0 && <p className="receipt-failed-before">{t("receipt.failedBefore", { count: failedBefore.length, checks: failedBefore.join(", ") })}</p>}
        <dl>
          <dt>{t("receipt.identity")}</dt><dd><code>{record.id}</code></dd>
          <dt>{t("receipt.submitted")}</dt><dd><time dateTime={record.submitted_at}>{new Date(record.submitted_at).toLocaleString(i18n.language)}</time></dd>
          <dt>{t("receipt.submitter")}</dt><dd>{record.provider} · {record.model ?? t("receipt.providerDefault")}<br /><code>{record.bot_id} / {record.session_id}</code></dd>
          {!stamp && scope(r.scope_key, r.review_round)}
        </dl>
        <div className="receipt-parent">
          <strong>{t("receipt.parentDecision")}</strong>
          {decisions?.[record.id] ? <>
            {decisions[record.id].topLevel && <p>{t("receipt.noParent")}</p>}
            {decisions[record.id].state && <p>{t("receipt.sourceState", { state: t(`orchestration.state.${decisions[record.id].state}`) })}</p>}
            {decisions[record.id].review && <p>{decisions[record.id].review}</p>}</> : <p className="muted">{t("receipt.decisionElsewhere")}</p>}
        </div>
        {stamp ? <>
          <section aria-label={t("receipt.recorded")}>
            <h5>{t("receipt.recorded")}</h5>
            <dl>
              <dt>{t("receipt.step")}</dt><dd>{stamp.step} {stamp.review_round != null && t("receipt.round", { n: stamp.review_round })}</dd>
              <dt>{t("receipt.run")}</dt><dd><code>{stamp.run_id}</code></dd>
              {stamp.candidate && code(stamp.candidate, t(stamp.candidate.dirty ? "receipt.changes" : "receipt.noChanges"))}
            </dl>
          </section>
          {(reported || r.scope_key) && <section aria-label={t("receipt.reported")}>
            <h5>{t("receipt.reported")}</h5>
            <dl>{scope(r.scope_key, r.review_round)}{reported}</dl>
          </section>}
        </> : reported && <>
          <h5>{t("receipt.candidate")}</h5>
          <dl>{reported}</dl>
        </>}
        <h5>{t("receipt.specs")}</h5>
        {r.specs.length ? r.specs.map((s) => <div key={s.id}><strong>{s.id}</strong>{evidence([s.file])}</div>) : <p className="muted">{t("receipt.none")}</p>}
        {r.quality && <section>
          {r.quality.risk && <p>{t("receipt.risk")} · {t("receipt."+r.quality.risk.category)} · {r.quality.risk.reason}</p>}
          <p>{r.quality.diagnosis ?? r.quality.no_live_reason}</p>
          {r.quality.scenarios.map(s => <div key={s.id}>
            <strong>{s.id} · {t("receipt."+s.surface)} · {t("receipt.status."+s.status)}</strong>
            <p>{s.journey}</p><p>{t("receipt.expected")} · {s.expected}</p><p>{t("receipt.observed")} · {s.observed}</p>
            <p>{[s.console,s.network,s.logs,s.contents].filter(Boolean).join(" · ")}</p>{evidence(s.evidence)}
          </div>)}
          {r.quality.findings.map(f => <div key={f.id}>
            <strong>{f.id} · {t("planReview."+f.severity)} {f.requirement}</strong>
            <p>{f.scenario} · {f.location}</p><p>{f.consequence}</p><p>{f.correction}</p>{evidence(f.evidence)}
          </div>)}
          {r.quality.responses.map(x => <div key={x.id}>
            <strong>{x.id} · {t("receipt."+x.status)}</strong><p>{x.reason}</p><p>{x.scenario} {x.regressions}</p>{evidence(x.evidence)}
          </div>)}
        </section>}
        <h5>{t("receipt.checks")}</h5>
        {r.checks.length ? <ul>{r.checks.map((check, i) => <li key={i}>
          <strong>{check.name}</strong> · {t(`receipt.status.${check.status}`)}
          {check.command && <pre>{check.command}</pre>}
          {check.exit_code != null && <span>{t("receipt.exitCode", { code: check.exit_code })}</span>}
          {/* The reason is the bot's words: quoted, never Sonata's. */}
          {check.reason && <blockquote className="receipt-reason">{check.reason}</blockquote>}{evidence(check.evidence)}
        </li>)}</ul> : <p className="muted">{t("receipt.none")}</p>}
        <h5>{t("receipt.coverage")}</h5>
        {r.coverage.length ? <ul>{r.coverage.map((c) => <li key={`${c.spec_id}:${c.requirement_id}`}>
          <strong>{c.spec_id}:{c.requirement_id}</strong> · {t(`receipt.status.${c.status}`)}
          {c.reason && <p>{c.reason}</p>}{evidence(c.evidence)}
        </li>)}</ul> : <p className="muted">{t("receipt.noCoverage")}</p>}
        {r.limitations.length > 0 && <><h5>{t("receipt.limitations")}</h5><ul>{r.limitations.map((limit, i) => <li key={i}>{limit}</li>)}</ul></>}
      </section>;
    })}
  </details>;
}
