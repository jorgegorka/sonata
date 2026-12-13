import { createSignal, createEffect } from "solid-js";
import i18n, { t } from "./i18n";
import { MessageLink } from "./Markdown";
import { useProjectApi } from "./context";
import type {
  RecordedReceipt,
  ReceiptArtifactState,
  ReceiptCandidate,
  Orchestration,
  OrchestrationTaskState,
} from "../api";
import { opensPrograms } from "../files";

export type Decision = { state?: OrchestrationTaskState; review: string | null; topLevel?: boolean };
export function receiptDecisions(run: Orchestration): Record<string, Decision> {
  const decisions: Record<string, Decision> = {};
  const receipts = [...(run.final_receipts ?? []), ...run.tasks.flatMap((t) => t.receipts ?? [])];
  for (const receipt of receipts) {
    const task = run.tasks.find(
      (task) =>
        task.session_id === receipt.session_id ||
        run.executions?.some((e) => e.spec.key === task.spec.key && e.session_ids.includes(receipt.session_id)),
    );
    if (task?.receipts?.some((r) => r.id === receipt.id))
      decisions[receipt.id] = { state: task.state, review: task.review };
  }
  return decisions;
}

export default function ReceiptDetails(props: {
  receipts?: RecordedReceipt[];
  messageId?: string | null;
  decisions?: Record<string, Decision>;
  onError: (error: unknown) => void;
}) {
  const api = useProjectApi();
  const [expanded, setExpanded] = createSignal(false);
  const [states, setStates] = createSignal<ReceiptArtifactState[] | null>(null);
  createEffect(
    () => expanded() && props.messageId,
    (id) => {
      let live = true;
      setStates(null);
      if (id)
        api
          .receiptArtifacts(id)
          .then((value) => {
            if (live) setStates(value);
          })
          .catch((error: unknown) => {
            if (live) props.onError(error);
          });
      return () => {
        live = false;
      };
    },
  );
  if (!(props.receipts ?? []).length) return <p class="muted receipt-missing">{t("receipt.missing")}</p>;
  const code = (candidate: ReceiptCandidate, dirty: string) => (
    <>
      {(["repository", "worktree", "branch", "base_sha", "head_sha"] as const).map((key) => (
        <>
          <dt>{t(`receipt.${key}`)}</dt>
          <dd>
            <code>{candidate[key]}</code>
          </dd>
        </>
      ))}
      <dt>{t("receipt.workingTree")}</dt>
      <dd>{dirty}</dd>
    </>
  );
  const scope = (key: string | null | undefined, round: number | null | undefined) =>
    key && (
      <>
        <dt>{t("receipt.scope")}</dt>
        <dd>
          {key} {round != null && t("receipt.round", { n: round })}
        </dd>
      </>
    );
  return (
    <details class="receipt-details" onToggle={(event) => setExpanded(event.currentTarget.open)}>
      <summary>{t("receipt.title", { count: (props.receipts ?? []).length })}</summary>
      <p class="muted">{t("receipt.explanation")}</p>
      {(props.receipts ?? []).map((record) => {
        const r = record.report;
        const stamp = record.stamp;
        const reported = r.candidate
          ? code(r.candidate, t(r.candidate.dirty ? "receipt.dirty" : "receipt.clean"))
          : null;
        const evidence = (references: string[]) => (
          <ul class="receipt-evidence">
            {[...new Set(references)].map((reference) => {
              const index = record.artifacts.findIndex((a) => a.reference === reference);
              const artifact = record.artifacts[index];
              const available = states()?.find((s) => s.receipt_id === record.id && s.index === index)?.available;
              if (!artifact && /^https?:\/\//.test(reference))
                return (
                  <li>
                    <MessageLink href={reference}>{reference}</MessageLink>
                    <span class="muted"> · {t("receipt.external")}</span>
                  </li>
                );
              if (!artifact)
                return (
                  <li>
                    {reference} · {t("receipt.unattached")}
                  </li>
                );
              return (
                <li>
                  <span>{artifact.attachment.name}</span>
                  <code class="receipt-path">{artifact.attachment.path}</code>
                  <span class="muted">{artifact.attachment.sha256 ? t("receipt.hash") : t("receipt.unverified")}</span>
                  {artifact.attachment.sha256 && <code class="receipt-hash">{artifact.attachment.sha256}</code>}
                  {available === false ? (
                    <strong>{t("receipt.unavailable")}</strong>
                  ) : (
                    props.messageId && (
                      <span class="receipt-actions">
                        {!opensPrograms(artifact.attachment.name) && (
                          <button
                            aria-label={`${t("message.open")} ${artifact.attachment.name}`}
                            onClick={() =>
                              void api
                                .openReceiptArtifact(props.messageId!, record.id, index, false)
                                .catch(props.onError)
                            }
                          >
                            {t("message.open")}
                          </button>
                        )}
                        <button
                          aria-label={`${t("message.reveal")} ${artifact.attachment.name}`}
                          onClick={() =>
                            void api.openReceiptArtifact(props.messageId!, record.id, index, true).catch(props.onError)
                          }
                        >
                          {t("message.reveal")}
                        </button>
                      </span>
                    )
                  )}
                </li>
              );
            })}
          </ul>
        );
        // Sonata accepted these only because its setup check saw them fail before the change.
        const failedBefore =
          r.verdict === "passed"
            ? [...new Set(r.checks.filter((c) => c.status === "failed_before").map((c) => c.name))]
            : [];
        return (
          <section class="receipt-record" aria-label={`${t(`receipt.stage.${r.stage}`)} · ${record.id}`}>
            <h4>
              {t(`receipt.stage.${r.stage}`)}{" "}
              <span class={`receipt-verdict ${r.verdict}`}>
                <span class="sr-only">
                  {t("receipt.reportedVerdict", { verdict: t(`receipt.status.${r.verdict}`) })}
                </span>
                <span aria-hidden="true">{t(`receipt.status.${r.verdict}`)}</span>
              </span>
            </h4>
            {failedBefore.length > 0 && (
              <p class="receipt-failed-before">
                {t("receipt.failedBefore", { count: failedBefore.length, checks: failedBefore.join(", ") })}
              </p>
            )}
            <dl>
              <dt>{t("receipt.identity")}</dt>
              <dd>
                <code>{record.id}</code>
              </dd>
              <dt>{t("receipt.submitted")}</dt>
              <dd>
                <time datetime={record.submitted_at}>
                  {new Date(record.submitted_at).toLocaleString(i18n.language)}
                </time>
              </dd>
              <dt>{t("receipt.submitter")}</dt>
              <dd>
                {record.provider} · {record.model ?? t("receipt.providerDefault")}
                <br />
                <code>
                  {record.bot_id} / {record.session_id}
                </code>
              </dd>
              {!stamp && scope(r.scope_key, r.review_round)}
            </dl>
            <div class="receipt-parent">
              <strong>{t("receipt.parentDecision")}</strong>
              {props.decisions?.[record.id] ? (
                <>
                  {props.decisions[record.id].topLevel && <p>{t("receipt.noParent")}</p>}
                  {props.decisions[record.id].state && (
                    <p>
                      {t("receipt.sourceState", {
                        state: t(`orchestration.state.${props.decisions[record.id].state}`),
                      })}
                    </p>
                  )}
                  {props.decisions[record.id].review && <p>{props.decisions[record.id].review}</p>}
                </>
              ) : (
                <p class="muted">{t("receipt.decisionElsewhere")}</p>
              )}
            </div>
            {stamp ? (
              <>
                <section aria-label={t("receipt.recorded")}>
                  <h5>{t("receipt.recorded")}</h5>
                  <dl>
                    <dt>{t("receipt.step")}</dt>
                    <dd>
                      {stamp.step} {stamp.review_round != null && t("receipt.round", { n: stamp.review_round })}
                    </dd>
                    <dt>{t("receipt.run")}</dt>
                    <dd>
                      <code>{stamp.run_id}</code>
                    </dd>
                    {stamp.candidate &&
                      code(stamp.candidate, t(stamp.candidate.dirty ? "receipt.changes" : "receipt.noChanges"))}
                  </dl>
                </section>
                {(reported || r.scope_key) && (
                  <section aria-label={t("receipt.reported")}>
                    <h5>{t("receipt.reported")}</h5>
                    <dl>
                      {scope(r.scope_key, r.review_round)}
                      {reported}
                    </dl>
                  </section>
                )}
              </>
            ) : (
              reported && (
                <>
                  <h5>{t("receipt.candidate")}</h5>
                  <dl>{reported}</dl>
                </>
              )
            )}
            <h5>{t("receipt.specs")}</h5>
            {r.specs.length ? (
              r.specs.map((s) => (
                <div>
                  <strong>{s.id}</strong>
                  {evidence([s.file])}
                </div>
              ))
            ) : (
              <p class="muted">{t("receipt.none")}</p>
            )}
            {r.quality && (
              <section>
                {r.quality.risk && (
                  <p>{t("receipt.risk")} · {t(`receipt.${r.quality.risk.category}`)} · {r.quality.risk.reason}</p>
                )}
                <p>{r.quality.diagnosis ?? r.quality.no_live_reason}</p>
                {r.quality.scenarios.map((scenario) => (
                  <div>
                    <strong>
                      {scenario.id} · {t(`receipt.${scenario.surface}`)} · {t(`receipt.status.${scenario.status}`)}
                    </strong>
                    <p>{scenario.journey}</p>
                    <p>{t("receipt.expected")} · {scenario.expected}</p>
                    <p>{t("receipt.observed")} · {scenario.observed}</p>
                    <p>{[scenario.console, scenario.network, scenario.logs, scenario.contents].filter(Boolean).join(" · ")}</p>
                    {evidence(scenario.evidence)}
                  </div>
                ))}
                {r.quality.findings.map((finding) => (
                  <div>
                    <strong>{finding.id} · {t(`planReview.${finding.severity}`)} {finding.requirement}</strong>
                    <p>{finding.scenario} · {finding.location}</p>
                    <p>{finding.consequence}</p>
                    <p>{finding.correction}</p>
                    {evidence(finding.evidence)}
                  </div>
                ))}
                {r.quality.responses.map((response) => (
                  <div>
                    <strong>{response.id} · {t(`receipt.${response.status}`)}</strong>
                    <p>{response.reason}</p>
                    <p>{response.scenario} {response.regressions}</p>
                    {evidence(response.evidence)}
                  </div>
                ))}
              </section>
            )}
            <h5>{t("receipt.checks")}</h5>
            {r.checks.length ? (
              <ul>
                {r.checks.map((check) => (
                  <li>
                    <strong>{check.name}</strong> · {t(`receipt.status.${check.status}`)}
                    {check.command && <pre>{check.command}</pre>}
                    {check.exit_code != null && <span>{t("receipt.exitCode", { code: check.exit_code })}</span>}
                    {/* The reason is the bot's words: quoted, never Sonata's. */}
                    {check.reason && <blockquote class="receipt-reason">{check.reason}</blockquote>}
                    {evidence(check.evidence)}
                  </li>
                ))}
              </ul>
            ) : (
              <p class="muted">{t("receipt.none")}</p>
            )}
            <h5>{t("receipt.coverage")}</h5>
            {r.coverage.length ? (
              <ul>
                {r.coverage.map((c) => (
                  <li>
                    <strong>
                      {c.spec_id}:{c.requirement_id}
                    </strong>{" "}
                    · {t(`receipt.status.${c.status}`)}
                    {c.reason && <p>{c.reason}</p>}
                    {evidence(c.evidence)}
                  </li>
                ))}
              </ul>
            ) : (
              <p class="muted">{t("receipt.noCoverage")}</p>
            )}
            {r.limitations.length > 0 && (
              <>
                <h5>{t("receipt.limitations")}</h5>
                <ul>
                  {r.limitations.map((limit) => (
                    <li>{limit}</li>
                  ))}
                </ul>
              </>
            )}
          </section>
        );
      })}
    </details>
  );
}
