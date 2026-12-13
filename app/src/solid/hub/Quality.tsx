import { createMemo } from "solid-js";
import { t } from "../i18n";
import { useProjectApi } from "../context";
import LessonsPanel from "../LessonsPanel";
import { useLessons } from "../feedback";
import { useProblems } from "../feedback";
import PlanReviewDetails from "../PlanReviewDetails";
import { createAction } from "../actions";
import type { Review } from "../../hub/types";
import {
  byDate,
  DateTime,
  Day,
  Evidence,
  Feedback,
  localDay,
  matches,
  Records,
  Result,
  reviewId,
  runOwner,
  Search,
  Select,
  Status,
  Trace,
  useHub,
  useRead,
} from "./shared";

export function Lessons() {
  const h = useHub();
  const { lessons, answered } = useLessons(h.onError);
  const search = (
    <Search>
      <Select field="status" options={["proposed", "kept", "discarded", "retired"]} />
    </Search>
  );
  return (
    <>
      {search}
      {content()}
    </>
  );
  function content() {
    const q = h.filter;
    const filtered =
      lessons()?.filter(
        (l) =>
          matches(q.search, l.text, l.author) &&
          (!q.status || q.status === l.state) &&
          (!q.feature || (l.run_id && runOwner(h, l.run_id) === q.feature)),
      ) ?? null;
    return (
      <>
        <LessonsPanel
          lessons={filtered}
          onAnswer={answered}
          onError={h.onError}
          origin={(l) => (
            <div>
              <Status value={l.state} /> · <DateTime date={l.created_at} />
              {l.run_id && (
                <button class="link-button" onClick={() => h.go("runs", { selected: l.run_id! })}>
                  {h.runs.find((r) => r.id === l.run_id)?.name ?? t("hub.runs")} · {l.step_id} {l.round}
                </button>
              )}
              <Result id={l.result_message} label={t("hub.reviews")} />
            </div>
          )}
        />
      </>
    );
  }
}

function PlanRounds(props: { id: string }) {
  const api = useProjectApi(),
    h = useHub();
  const state = useRead(
    () => props.id,
    () => h.revision,
    () => api.planDetail(props.id),
  );
  return <>{content()}</>;
  function content() {
    if (!state.data) return <Feedback {...state} />;
    const gate = state.data.control?.plan_review;
    return gate ? <PlanReviewDetails tasks={state.data.tasks} review={gate} onError={h.onError} /> : null;
  }
}
function ReviewDetail(props: { review: Review }) {
  const h = useHub();
  return <>{content()}</>;
  function content() {
    const review = props.review;
    const history = h.reviews
      .filter((x) => x.run === review.run && x.quality && (x.quality.findings.length || x.quality.responses.length))
      .sort((a, b) => a.date.localeCompare(b.date));
    const later = h.reviews
      .filter(
        (x) =>
          x.run === props.review.run &&
          x.step === props.review.step &&
          x.plan === props.review.plan &&
          x.date > props.review.date,
      )
      .sort(byDate);
    return (
      <>
        <h2>{review.title}</h2>
        {review.writer && (
          <p>{t("overview.reviewSkipped", { bot: h.bots.find((b) => b.id === review.writer)?.handle ?? review.writer })}</p>
        )}
        <p>
          {review.reviewer ?? h.bots.find((b) => b.id === review.bot)?.handle ?? review.bot}{" "}
          {review.round && t("receipt.round", { n: review.round })} <code>{review.commit}</code>
        </p>
        {review.overridden && <p>{t("overview.overridden")}</p>}
        <p>
          <Status value={props.review.status} /> · <DateTime date={props.review.date} />
        </p>
        <Trace run={props.review.run} except="reviews" />
        {history.map((entry) => (
          <section>
            <strong>{entry.title} {t("receipt.round", { n: entry.round })}</strong>
            {entry.quality?.findings.map((finding) => (
              <p>{finding.id} · {t(`planReview.${finding.severity}`)} · {finding.scenario}</p>
            ))}
            {entry.quality?.responses.map((response) => (
              <p>{response.id} · {t(`receipt.${response.status}`)} · {response.reason}</p>
            ))}
            <Result id={entry.message} />
          </section>
        ))}
        {later.length > 0 && (
          <div class="hub-section">
            <h2>{t("hub.revisions")}</h2>
            {later.map((x) => (
              <button onClick={() => h.update({ selected: reviewId(x) })}>
                <DateTime date={x.date} /> · <Status value={x.status} />
              </button>
            ))}
          </div>
        )}
        {props.review.plan ? (
          <PlanRounds id={props.review.plan} />
        ) : props.review.message ? (
          <Evidence id={props.review.message} receipt={props.review.receipt} />
        ) : (
          <p>{t("receipt.missing")}</p>
        )}
      </>
    );
  }
}
const groups = ["passed", "failed", "blocked", "skipped", "outstanding"];
// Count individual checks when recorded. A verdict is the fallback for a review
// without checks. A blocking or skipped verdict must remain discoverable too.
function outcomes(r: { status: string; checks: { status: string }[] }) {
  const checks = r.checks.map((c) => c.status);
  if (!checks.length || (r.status !== "passed" && !checks.some((s) => group(s) === group(r.status))))
    checks.push(r.status);
  return checks;
}
const group = (s: string) =>
  s === "changes_needed" || s === "failed_before" ? "failed" : s === "unknown" ? "outstanding" : s;
export function Reviews() {
  const h = useHub(),
    api = useProjectApi();
  const { busy, act } = createAction(h.onError);
  const { problems, answered } = useProblems(() => [], h.onError);
  const summary = createMemo(() => {
    const reports = (problems() ?? []).map((p) => ({
      id: p.id,
      title: p.text,
      bot: p.bot_id ?? "",
      reviewer: p.handle,
      run: p.run_id ?? "",
      stage: "problem",
      status: "outstanding",
      date: p.last_at,
      checks: [],
      severity: [],
      message: null,
      roots: p.work_items,
    }));
    const all = [...h.reviews, ...reports].sort(byDate);
    const reviewers = new Map(h.bots.map((b) => [b.id, b.handle]));
    for (const row of all) if (row.bot && !reviewers.has(row.bot)) reviewers.set(row.bot, row.reviewer || row.bot);
    const stages = [...new Set(all.map((r) => r.stage).filter((x): x is string => !!x))];
    return { reports, all, reviewers, stages };
  });
  const search = (
    <Search>
      <Select
        field="stage"
        options={[
          ...summary().stages.map((s): [string, string] => [
            s,
            t(s === "problem" ? "hub.problem" : "receipt.stage." + s),
          ]),
          "proof",
        ]}
      />

      <Select field="bot" options={[...summary().reviewers.entries()]} />
      <Select field="severity" options={["critical", "major", "suggestion"]} />
      <Select
        field="status"
        options={[
          ...groups.map((s): [string, string] => [s, t(["hub." + s, "receipt.status." + s])]),
          "changes_needed",
          "failed_before",
          "failed_as_expected",
          "unknown",
        ]}
      />

      <Day />
      {h.filter.run && <button onClick={() => h.update({ run: undefined })}>{t("hub.runs")} ×</button>}
    </Search>
  );
  return (
    <>
      <div class="hub-stats">
        {groups.map((status) => (
          <button onClick={() => h.go("reviews", { status })}>
            <strong>
              {
                summary()
                  .all.flatMap(outcomes)
                  .map(group)
                  .filter((s) => s === status).length
              }
            </strong>
            <Status value={status} />
          </button>
        ))}
      </div>
      {search}
      {content()}
    </>
  );
  function content() {
    const q = h.filter;
    const { reports, all, reviewers } = summary();
    const rows = all.filter((r) => {
      const reviewer = r.reviewer ?? reviewers.get(r.bot);
      const owner =
        runOwner(h, r.run) ?? ("roots" in r ? h.deliveries.find((d) => r.roots.includes(d.id))?.feature : null);
      return (
        matches(q.search, r.title, reviewer, ...r.checks.map((c) => c.name)) &&
        (!q.feature || owner === q.feature) &&
        (!q.run || q.run === r.run) &&
        (!q.stage || r.stage === q.stage || (q.stage === "proof" && "proof" in r && r.proof)) &&
        (!q.bot || r.bot === q.bot) &&
        (!q.severity || r.severity.some((s) => s === q.severity)) &&
        (!q.date || q.date === localDay(r.date)) &&
        (!q.status ||
          (!groups.includes(q.status) && r.status === q.status) ||
          outcomes(r).some((s) => s === q.status || group(s) === q.status))
      );
    });
    const selected = h.reviews.find((r) => reviewId(r) === q.selected);
    const problem = reports.find((r) => r.id === q.selected);

    return (
      <>
        <Records
          rows={rows.map((r) => ({
            id: "id" in r ? r.id : reviewId(r),
            title: r.title,
            meta: (
              <>
                <Status value={r.status} /> · {r.reviewer ?? reviewers.get(r.bot)} · <DateTime date={r.date} />
                {r.checks.map((c) => (
                  <div>
                    {c.name} · <Status value={c.status} />
                  </div>
                ))}
              </>
            ),
          }))}
          detail={
            selected ? (
              <ReviewDetail review={selected} />
            ) : (
              problem && (
                <>
                  <h2>{t("hub.problem")}</h2>
                  <p>{problem.title}</p>
                  {problem.run && <Trace run={problem.run} />}
                  <button
                    disabled={busy()}
                    onClick={() =>
                      act(async () => {
                        answered(await api.dismissProblem(problem.id));
                        h.update({ selected: undefined });
                      })
                    }
                  >
                    {t("overview.problems.dismiss")}
                  </button>
                </>
              )
            )
          }
        />
      </>
    );
  }
}
