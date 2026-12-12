import { createMemo, For } from "solid-js";
import { t } from "../i18n";
import { useLessons } from "../feedback";
import { byDate, DateTime, requirements, reviewId, specId, Status, useHub, type Page } from "./shared";
import { Progress, progress } from "./Progress";
import { Answer } from "./Answer";
import type { Filter } from "../../hub/types";

export default function Dashboard() {
  const h = useHub(),
    { go } = h;
  const { lessons } = useLessons(h.onError);
  const summary = createMemo(() => {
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
    const suggested = lessons()?.filter((l) => l.state === "proposed").length ?? 0;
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
    return {
      features,
      active,
      paused,
      pending,
      plans,
      reviews,
      suggested,
      rows,
      next,
      recent,
      questions,
      needs: pending.length + paused.length + plans.length + reviews.length + suggested + questions.length,
    };
  });
  const metric = (label: string, count: number, page: Page, filter: Filter) => (
    <button onClick={() => go(page, filter)}>
      <strong>{count}</strong>
      {t("hub." + label)}
    </button>
  );

  return (
    <section class="hub-dashboard">
      <div class="hub-stats">
        {metric("features", summary().features.length, "roadmap", { status: "active" })}
        {metric("activeRuns", summary().active.length, "runs", { status: "active" })}
        {metric("paused", h.runs.filter((r) => r.status === "paused").length, "runs", { status: "paused" })}
        {metric("unassigned", h.deliveries.filter((d) => !d.feature).length, "roadmap", {
          view: "deliveries",
          status: "unassigned",
        })}
      </div>
      {!!summary().needs && (
        <section class="hub-attention">
          <h2>{t("overview.needsYou")}</h2>
          {summary().pending.map((s) => (
            <button onClick={() => go("specs", { selected: specId(s) })}>
              {s.name} · {t("hub.waiting")} →
            </button>
          ))}
          {summary().plans.map((p) => (
            <button onClick={() => go("plans", { selected: p.id })}>
              {p.title} · {p.phase ? t("planReview." + p.phase) : t("parts.approvalNeeded")} →
            </button>
          ))}
          {summary().paused.map((r) => (
            <button onClick={() => go("runs", { selected: r.id })}>
              {r.name} · <Status value={r.pause ?? r.status} /> →
            </button>
          ))}
          {summary().reviews.map((r) => (
            <button onClick={() => go("reviews", { selected: reviewId(r) })}>
              {r.title} · <Status value={r.status} /> →
            </button>
          ))}
          {summary().suggested > 0 && (
            <button onClick={() => go("lessons", { status: "proposed" })}>
              {t("hub.proposed")} · {t("hub.lessons")} ({summary().suggested}) →
            </button>
          )}
          <For each={summary().questions.map((session) => session.id)}>
            {(id) => {
              const session = () => summary().questions.find((s) => s.id === id)!;
              return (
                <details>
                  <summary>
                    {h.bots.find((b) => b.id === session().bot_id)?.handle} · {t("overview.answer")}
                  </summary>
                  <Answer session={session()} />
                </details>
              );
            }}
          </For>
        </section>
      )}
      <div class="hub-dashboard-grid">
        <section>
          <h2>{t("hub.coverage")}</h2>
          <div class="hub-stats coverage">
            {metric("approved", summary().rows.length, "specs", { view: "requirements" })}
            {(["planned", "implemented", "verified"] as const).map((k) => (
              <div>
                {metric(k, summary().rows.filter((r) => r.row[k]).length, "specs", {
                  view: "requirements",
                  status: k,
                })}
              </div>
            ))}
          </div>
          {summary().features.some((f) => f.position === "now" || progress(h, f).runs.length) && (
            <h2>{t("hub.progress")}</h2>
          )}
          {summary().features.map((f) => {
            const { runs, plans } = progress(h, f);
            if (f.position !== "now" && !runs.length) return null;
            const ids = new Set(runs.map((r) => r.id));
            const plan = plans.find((p) => p.status !== "completed");
            const run = runs.find((r) => !r.ended);
            const phase = summary().pending.some((s) => ids.has(s.run))
              ? t("hub.waiting")
              : plan
                ? t("hub.plans") + " · " + t("hub." + plan.status)
                : run
                  ? t("hub." + run.status)
                  : t("hub." + f.position);
            return (
              <button class="hub-line" onClick={() => go("roadmap", { selected: f.id })}>
                <strong>{f.title}</strong> · {phase}
                <Progress feature={f} />
              </button>
            );
          })}
          {(!!summary().next.length || !!h.milestones.length) && <h2>{t("hub.upcoming")}</h2>}
          {summary()
            .next.slice(0, 4)
            .map((f) => (
              <button class="hub-line" onClick={() => go("roadmap", { selected: f.id })}>
                {t("hub." + f.position)} · {f.title} {f.target}
              </button>
            ))}
          {h.milestones.slice(0, 4).map((m) => (
            <button class="hub-line" onClick={() => go("roadmap", { view: "timeline" })}>
              ◆ {m.title} {m.target}
            </button>
          ))}
        </section>
        <section>
          <h2>{t("hub.recent")}</h2>
          {!summary().recent.length && <p class="muted">{t("hub.empty")}</p>}
          {summary().recent.map((a) => (
            <button class="hub-line" onClick={a.open}>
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
