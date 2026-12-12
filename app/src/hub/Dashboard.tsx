import { useTranslation } from "react-i18next";
import { useLessons } from "../components/useLessons";
import { byDate, DateTime, requirements, reviewId, specId, Status, useHub, type Page } from "./shared";
import { Progress, progress } from "./Roadmap";
import { Answer } from "./Runs";
import type { Filter } from "./types";

export default function Dashboard() {
  const { t } = useTranslation(),
    h = useHub(),
    { go } = h;
  const { lessons } = useLessons(h.onError);
  const features = h.features.filter((f) => !f.archived_at && !f.completed_at);
  const active = h.runs.filter((r) => r.status === "running" || r.status === "paused");
  const pending = h.specs.filter((s) => s.current && s.status === "waiting");
  const plans = h.plans.filter(
    (p) =>
      p.controlled &&
      p.status === "proposed" &&
      (!p.phase || ["awaiting_approval", "blocked", "review_limit_reached"].includes(p.phase)),
  );
  const paused = h.runs.filter((r) => r.status === "paused" && !pending.some((s) => s.run === r.id));
  const questions = h.sessions.filter((s) => s.waiting_question_id || s.status === "needs_attention");
  const reviews = h.reviews.filter(
    (r) =>
      active.some((run) => run.id === r.run) &&
      ["failed", "changes_needed", "blocked"].includes(r.status) &&
      !h.reviews.some((x) => x.run === r.run && x.step === r.step && x.plan === r.plan && x.date > r.date),
  );
  const suggested = lessons?.filter((l) => l.state === "proposed").length ?? 0;
  const rows = requirements(h.specs);
  const next = features
    .filter((f) => f.position !== "now")
    .sort((a, b) => (a.position === b.position ? 0 : a.position === "next" ? -1 : 1));
  const recent = [
    ...h.runs.map((r) => ({
      date: r.ended ?? r.activity ?? r.started,
      title: r.name,
      status: r.status,
      open: () => go("runs", { selected: r.id }),
    })),
    ...h.reviews.map((r) => ({
      date: r.date,
      title: r.title,
      status: r.status,
      open: () => go("reviews", { selected: reviewId(r) }),
    })),
    ...h.specs
      .filter((s) => s.decided)
      .map((s) => ({
        date: s.decided!,
        title: s.name,
        status: s.status,
        open: () => go("specs", { selected: specId(s) }),
      })),
    ...h.features.map((f) => ({
      date: f.updated_at,
      title: f.title,
      status: f.completed_at ? "completed" : f.position,
      open: () => go("roadmap", { selected: f.id }),
    })),
  ]
    .sort(byDate)
    .slice(0, 5);
  const metric = (label: string, count: number, page: Page, filter: Filter) => (
    <button onClick={() => go(page, filter)}>
      <strong>{count}</strong>
      {t("hub." + label)}
    </button>
  );
  const needs = pending.length + paused.length + plans.length + reviews.length + suggested + questions.length;
  return (
    <section className="hub-dashboard">
      <div className="hub-stats">
        {metric("features", features.length, "roadmap", { status: "active" })}
        {metric("activeRuns", active.length, "runs", { status: "active" })}
        {metric("paused", h.runs.filter((r) => r.status === "paused").length, "runs", { status: "paused" })}
        {metric("unassigned", h.deliveries.filter((d) => !d.feature).length, "roadmap", {
          view: "deliveries",
          status: "unassigned",
        })}
      </div>
      {!!needs && (
        <section className="hub-attention">
          <h2>{t("overview.needsYou")}</h2>
          {pending.map((s) => (
            <button key={specId(s)} onClick={() => go("specs", { selected: specId(s) })}>
              {s.name} · {t("hub.waiting")} →
            </button>
          ))}
          {plans.map((p) => (
            <button key={p.id} onClick={() => go("plans", { selected: p.id })}>
              {p.title} · {p.phase ? t("planReview." + p.phase) : t("parts.approvalNeeded")} →
            </button>
          ))}
          {paused.map((r) => (
            <button key={r.id} onClick={() => go("runs", { selected: r.id })}>
              {r.name} · <Status value={r.pause ?? r.status} /> →
            </button>
          ))}
          {reviews.map((r) => (
            <button key={reviewId(r)} onClick={() => go("reviews", { selected: reviewId(r) })}>
              {r.title} · <Status value={r.status} /> →
            </button>
          ))}
          {suggested > 0 && (
            <button onClick={() => go("lessons", { status: "proposed" })}>
              {t("hub.proposed")} · {t("hub.lessons")} ({suggested}) →
            </button>
          )}
          {questions.map((s) => (
            <details key={s.id + s.waiting_question_id}>
              <summary>
                {h.bots.find((b) => b.id === s.bot_id)?.handle} · {t("overview.answer")}
              </summary>
              <Answer session={s} />
            </details>
          ))}
        </section>
      )}
      <div className="hub-dashboard-grid">
        <section>
          <h2>{t("hub.coverage")}</h2>
          <div className="hub-stats coverage">
            {metric("approved", rows.length, "specs", { view: "requirements" })}
            {(["planned", "implemented", "verified"] as const).map((k) => (
              <div key={k}>
                {metric(k, rows.filter((r) => r.row[k]).length, "specs", { view: "requirements", status: k })}
              </div>
            ))}
          </div>
          {features.some((f) => f.position === "now" || progress(h, f).runs.length) && <h2>{t("hub.progress")}</h2>}
          {features.map((f) => {
            const { runs, plans } = progress(h, f);
            if (f.position !== "now" && !runs.length) return null;
            const ids = new Set(runs.map((r) => r.id));
            const plan = plans.find((p) => p.status !== "completed");
            const run = runs.find((r) => !r.ended);
            const phase = pending.some((s) => ids.has(s.run))
              ? t("hub.waiting")
              : plan
                ? t("hub.plans") + " · " + t("hub." + plan.status)
                : run
                  ? t("hub." + run.status)
                  : t("hub." + f.position);
            return (
              <button className="hub-line" key={f.id} onClick={() => go("roadmap", { selected: f.id })}>
                <strong>{f.title}</strong> · {phase}
                <Progress feature={f} />
              </button>
            );
          })}
          {(!!next.length || !!h.milestones.length) && <h2>{t("hub.upcoming")}</h2>}
          {next.slice(0, 4).map((f) => (
            <button className="hub-line" key={f.id} onClick={() => go("roadmap", { selected: f.id })}>
              {t("hub." + f.position)} · {f.title} {f.target}
            </button>
          ))}
          {h.milestones.slice(0, 4).map((m) => (
            <button className="hub-line" key={m.id} onClick={() => go("roadmap", { view: "timeline" })}>
              ◆ {m.title} {m.target}
            </button>
          ))}
        </section>
        <section>
          <h2>{t("hub.recent")}</h2>
          {!recent.length && <p className="muted">{t("hub.empty")}</p>}
          {recent.map((a, i) => (
            <button className="hub-line" key={i} onClick={a.open}>
              {a.title} · <Status value={a.status} />
              <br />
              <small>
                <DateTime date={a.date} />
              </small>
            </button>
          ))}
        </section>
      </div>
    </section>
  );
}
