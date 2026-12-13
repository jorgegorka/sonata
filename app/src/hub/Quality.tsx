import { useTranslation } from "react-i18next";
import { useProjectApi } from "../projectContext";
import LessonsPanel from "../components/LessonsPanel";
import { useLessons } from "../components/useLessons";
import { useProblems } from "../components/useProblems";
import PlanReviewDetails from "../components/PlanReviewDetails";
import { useAct } from "../components/useAct";
import type { Review } from "./types";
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
  const { t } = useTranslation(),
    h = useHub(),
    q = h.filter;
  const { lessons, answered } = useLessons(h.onError);
  const filtered =
    lessons?.filter(
      (l) =>
        matches(q.search, l.text, l.author) &&
        (!q.status || q.status === l.state) &&
        (!q.feature || (l.run_id && runOwner(h, l.run_id) === q.feature)),
    ) ?? null;
  return (
    <>
      <Search>
        <Select field="status" options={["proposed", "kept", "discarded", "retired"]} />
      </Search>
      <LessonsPanel
        lessons={filtered}
        onAnswer={answered}
        onError={h.onError}
        origin={(l) => (
          <div>
            <Status value={l.state} /> · <DateTime date={l.created_at} />
            {l.run_id && (
              <button className="link-button" onClick={() => h.go("runs", { selected: l.run_id! })}>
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

function PlanRounds({ id }: { id: string }) {
  const api = useProjectApi(),
    h = useHub();
  const state = useRead(id, h.revision, () => api.planDetail(id));
  if (!state.data) return <Feedback {...state} />;
  const gate = state.data.control?.plan_review;
  return gate ? <PlanReviewDetails tasks={state.data.tasks} review={gate} onError={h.onError} /> : null;
}
function ReviewDetail({ review: r }: { review: Review }) {
  const { t } = useTranslation(),
    h = useHub();
  const later = h.reviews
    .filter((x) => x.run === r.run && x.step === r.step && x.plan === r.plan && x.date > r.date)
    .sort(byDate);
  return (
    <>
      <h2>{r.title}</h2>
      {r.writer && <p>{t("overview.reviewSkipped", { bot: h.bots.find(b => b.id === r.writer)?.handle ?? r.writer })}</p>}
      <p>{r.reviewer ?? h.bots.find(b => b.id === r.bot)?.handle ?? r.bot} {r.round && t("receipt.round", { n: r.round })} <code>{r.commit}</code></p>
      {r.overridden && <p>{t("overview.overridden")}</p>}
      <p>
        <Status value={r.status} /> · <DateTime date={r.date} />
      </p>
      <Trace run={r.run} except="reviews" />
      {h.reviews.filter(x => x.run === r.run && x.quality && (x.quality.findings.length || x.quality.responses.length))
        .sort((a,b) => a.date.localeCompare(b.date)).map(x =>
          <section key={reviewId(x)}>
            <strong>{x.title} {t("receipt.round",{n:x.round})}</strong>
            {x.quality?.findings.map(f => <p key={f.id}>{f.id} · {t("planReview."+f.severity)} · {f.scenario}</p>)}
            {x.quality?.responses.map(a => <p key={a.id}>{a.id} · {t("receipt."+a.status)} · {a.reason}</p>)}
            <Result id={x.message} />
          </section>)}

      {later.length > 0 && (
        <div className="hub-section">
          <h2>{t("hub.revisions")}</h2>
          {later.map((x) => (
            <button key={reviewId(x)} onClick={() => h.update({ selected: reviewId(x) })}>
              <DateTime date={x.date} /> · <Status value={x.status} />
            </button>
          ))}
        </div>
      )}
      {r.plan ? (
        <PlanRounds id={r.plan} />
      ) : r.message ? (
        <Evidence id={r.message} receipt={r.receipt} />
      ) : (
        <p>{t("receipt.missing")}</p>
      )}
    </>
  );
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
  const { t } = useTranslation(),
    h = useHub(),
    q = h.filter,
    api = useProjectApi();
  const { busy, act } = useAct(h.onError);
  const { problems, answered } = useProblems([], h.onError);
  const reports = (problems ?? []).map((p) => ({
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
  const counts = all.flatMap(outcomes).map(group);
  return (
    <>
      <div className="hub-stats">
        {groups.map((status) => (
          <button key={status} onClick={() => h.go("reviews", { status })}>
            <strong>{counts.filter((s) => s === status).length}</strong>
            <Status value={status} />
          </button>
        ))}
      </div>
      <Search>
        <Select
          field="stage"
          options={[
            ...stages.map((s): [string, string] => [s, t(s === "problem" ? "hub.problem" : "receipt.stage." + s)]),
            "proof",
          ]}
        />
        <Select field="bot" options={[...reviewers.entries()]} />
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
        {q.run && <button onClick={() => h.update({ run: undefined })}>{t("hub.runs")} ×</button>}
      </Search>
      <Records
        rows={rows.map((r) => ({
          id: "id" in r ? r.id : reviewId(r),
          title: r.title,
          meta: (
            <>
              <Status value={r.status} /> · {r.reviewer ?? reviewers.get(r.bot)} · <DateTime date={r.date} />
              {r.checks.map((c, i) => (
                <div key={i}>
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
                  disabled={busy}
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
