import i18n, { t } from "./i18n";
import type { OrchestrationTask, PlanReview } from "../api";
import ReceiptDetails from "./ReceiptDetails";

export default function PlanReviewDetails(props: {
  review: PlanReview;
  tasks: OrchestrationTask[];
  onError: (e: unknown) => void;
}) {
  const { history, phase, assignments, accepted } = props.review;
  const current = history[history.length - 1];
  const ids = Object.keys(props.review.requirements);
  const covered = ids.filter((id) => accepted.includes(id) || assignments[id]?.length).length;
  const passed = phase === "awaiting_approval" || phase === "approved";
  const suggestions = current?.result?.report.findings.filter((f) => f.severity === "suggestion").length ?? 0;
  return (
    <div class="plan-review">
      <div role="status">
        <strong>{t(`planReview.${phase}`)}</strong>
        {current && <> · @{current.reviewer}</>}
        {!passed && (
          <>
            {" "}
            ·{" "}
            {t("planReview.round", {
              n: props.review.round,
              max: Math.max(props.review.round, props.review.config.max_rounds),
            })}
          </>
        )}
        <p>
          {t("planReview.metrics", { covered, total: ids.length, tasks: props.tasks.length, rounds: history.length })}
        </p>
        {passed && <p>{t("planReview.passed", { n: suggestions })}</p>}
        {props.review.error && <p class="error">{props.review.error}</p>}
      </div>
      <details>
        <summary>{t("planReview.assignments")}</summary>
        <ul>
          {ids.map((id) => (
            <li>
              <code>{id}</code> ·{" "}
              {assignments[id]
                ?.map((key) => props.tasks.find((task) => task.spec.key === key)?.spec.title ?? key)
                .join(", ") || t(accepted.includes(id) ? "planReview.accepted" : "planReview.unassigned")}
            </li>
          ))}
        </ul>
      </details>
      {history
        .slice()
        .reverse()
        .map((round) => {
          const result = round.result;
          const findings = result?.report.findings ?? [];
          return (
            <details open={round === current && !!result && !passed}>
              <summary>
                {t("planReview.review", { n: round.number })} · @{round.reviewer}
                {result && <> · {t(`receipt.status.${result.receipt.report.verdict}`)}</>}
              </summary>
              <div class="plan-round">
                <small class="muted">
                  {new Date(result?.receipt.submitted_at ?? round.started_at).toLocaleString(i18n.language)}
                </small>
                <strong>{t("planReview.writer")}</strong>
                <p>{round.writer_response}</p>
                <details>
                  <summary>{t("planReview.snapshot")}</summary>
                  <ol>
                    {round.tasks.map(({ spec }) => (
                      <li>
                        <b>
                          {spec.key} · {spec.title}
                        </b>
                        <p>{spec.instructions}</p>
                        {spec.depends_on.length > 0 && (
                          <p>{t("orchestration.dependencies", { names: spec.depends_on.join(", ") })}</p>
                        )}
                        <ul>
                          {spec.acceptance_criteria.map((criterion) => (
                            <li>{criterion}</li>
                          ))}
                        </ul>
                      </li>
                    ))}
                  </ol>
                </details>
                {result && (
                  <>
                    <p>{result.report.summary}</p>
                    {(["critical", "major", "suggestion"] as const).map((severity) => {
                      const group = findings.filter((f) => f.severity === severity);
                      return (
                        group.length > 0 && (
                          <div>
                            <strong>
                              {t(`planReview.${severity}`)} · {group.length}
                            </strong>
                            {group.map((f) => (
                              <div class="plan-finding">
                                <b>
                                  F{findings.indexOf(f) + 1} · {f.tasks.join(", ")} · {f.requirements.join(", ")}
                                </b>
                                <p>
                                  {f.problem} {f.consequence}
                                </p>
                                <p class="muted">{f.evidence}</p>
                                <p>{f.recommendation}</p>
                              </div>
                            ))}
                          </div>
                        )
                      );
                    })}
                    <ReceiptDetails receipts={[result.receipt]} messageId={result.message_id} onError={props.onError} />
                  </>
                )}
              </div>
            </details>
          );
        })}
    </div>
  );
}
