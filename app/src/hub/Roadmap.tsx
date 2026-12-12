import { type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { ask } from "@tauri-apps/plugin-dialog";
import { useProjectApi } from "../projectContext";
import { useAct } from "../components/useAct";
import type { Change, Delivery, Feature, Milestone, Position } from "./types";
import { matches, requirements, Search, Select, Status, Trace, useHub, useMounted, Views, type Hub } from "./shared";
import Graph from "./Graph";

const positions: Position[] = ["now", "next", "later"];
const lane = (f: Feature) => (f.completed_at ? "completed" : f.position);
export function progress(h: Hub, f: Feature) {
  const deliveries = h.deliveries.filter((d) => d.feature === f.id);
  const links = new Set(deliveries.map((d) => d.id));
  const plans = h.plans.filter((p) => p.delivery && links.has(p.delivery) && p.status !== "cancelled");
  const runs = h.runs.filter((r) => r.delivery && links.has(r.delivery));
  const rows = requirements(h.specs.filter((s) => runs.some((r) => r.id === s.run)));
  const dependencies = h.features.filter((d) => f.dependencies.includes(d.id) && !d.completed_at);
  const pending = deliveries.filter((d) => d.outcome !== "succeeded");
  const verified = rows.filter(({ row }) => row.verified).length;
  const done = plans.reduce((n, p) => n + p.done, 0),
    total = plans.reduce((n, p) => n + p.total, 0);
  return { deliveries, pending, runs, plans, dependencies, verified, rows, done, total };
}
export function Progress({ feature }: { feature: Feature }) {
  const hub = useHub(),
    { t } = useTranslation();
  const { deliveries, pending, dependencies, rows, verified, done, total } = progress(hub, feature);
  return (
    <span className="hub-progress">
      {total > 0 ? (
        <span>{t("overview.parts", { done, total })}</span>
      ) : (
        <span>
          {t("overview.deliveries")} ·{" "}
          {deliveries.length ? deliveries.length - pending.length + "/" + deliveries.length : 0}
        </span>
      )}
      {rows.length > 0 && (
        <span>
          {t("hub.verified")} · {verified}/{rows.length}
        </span>
      )}
      {dependencies.length > 0 && (
        <span className="warning-text">
          {t("hub.depends")} · {dependencies.map((d) => d.title).join(", ")}
        </span>
      )}
    </span>
  );
}
function useChange() {
  const api = useProjectApi(),
    { onError, reload } = useHub(),
    { busy, act } = useAct(onError);
  const change = (value: Change, after?: (id: string) => void) =>
    act(async () => {
      const id = await api.changeRoadmap(value);
      reload();
      after?.(id);
    });
  return { busy, change };
}
function Editor({
  feature,
  milestone,
  isMilestone,
  close,
}: {
  feature?: Feature;
  milestone?: Milestone;
  isMilestone: boolean;
  close: () => void;
}) {
  const { t } = useTranslation(),
    { features, milestones, update } = useHub(),
    { change, busy } = useChange();
  const source = feature ?? milestone;
  function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const get = (name: string) => String(data.get(name) ?? "").trim();
    const common = { id: source?.id, title: get("title"), target: get("target") || null };
    if (isMilestone) change({ kind: "milestone", ...common }, close);
    else
      change(
        {
          kind: "feature",
          ...common,
          description: get("description"),
          starts: get("starts") || null,
          position: get("position") as Position,
          priority: Number(get("priority")),
          milestone: get("milestone") || null,
          dependencies: data.getAll("dependencies").map(String),
        },
        (id) => update({ selected: id }),
      );
  }
  return (
    <form className="hub-form" onSubmit={save}>
      <h2>{t(isMilestone ? "hub.milestone" : feature ? "workflows.edit" : "hub.new")}</h2>
      <label>
        {t("hub.title")}
        <input autoFocus name="title" defaultValue={source?.title} required pattern=".*\S.*" />
      </label>
      {!isMilestone && (
        <>
          <label>
            {t("hub.description")}
            <textarea name="description" rows={3} defaultValue={feature?.description} />
          </label>
          <div className="hub-tools">
            <label>
              {t("hub.priority")}
              <select name="priority" defaultValue={feature?.priority ?? 2}>
                {[1, 2, 3, 4].map((n) => (
                  <option key={n} value={n}>
                    P{n}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {t("hub.position")}
              <select name="position" defaultValue={feature?.position ?? "next"}>
                {positions.map((x) => (
                  <option key={x} value={x}>
                    {t("hub." + x)}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {t("hub.milestone")}
              <select name="milestone" defaultValue={feature?.milestone ?? ""}>
                <option value="">—</option>
                {milestones.map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.title}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <label>
            {t("hub.starts")}
            <input type="date" name="starts" defaultValue={feature?.starts ?? ""} />
          </label>
        </>
      )}
      <label>
        {t("hub.target")}
        <input type="date" name="target" defaultValue={source?.target ?? ""} />
      </label>
      {!isMilestone && features.some((f) => f.id !== feature?.id) && (
        <fieldset>
          <legend>{t("hub.dependencies")}</legend>
          {features
            .filter((f) => f.id !== feature?.id && (!f.archived_at || feature?.dependencies.includes(f.id)))
            .map((f) => (
              <label key={f.id}>
                <input
                  type="checkbox"
                  name="dependencies"
                  value={f.id}
                  defaultChecked={feature?.dependencies.includes(f.id)}
                />
                {f.title}
              </label>
            ))}
        </fieldset>
      )}
      <div className="hub-tools">
        <button className="primary" disabled={busy}>
          {t("lessons.save")}
        </button>
        <button type="button" disabled={busy} onClick={close}>
          {t("lessons.cancel")}
        </button>
      </div>
    </form>
  );
}
function DeliveryRow({ delivery: d }: { delivery: Delivery }) {
  const { t } = useTranslation(),
    api = useProjectApi(),
    h = useHub(),
    { change, busy } = useChange();
  const start = useAct(h.onError);
  const primary = d.run ?? h.runs.find((r) => r.delivery === d.id && !r.parent)?.id;
  return (
    <div className="hub-line">
      <strong>{d.title}</strong> · <Status value={d.outcome ?? d.state} />
      <div className="hub-tools">
        <select
          aria-label={t("hub.feature")}
          disabled={busy}
          value={d.feature ?? ""}
          onChange={(e) => change({ kind: "link", delivery: d.id, feature: e.target.value || null })}
        >
          <option value="">{t("hub.unassigned")}</option>
          {h.features
            .filter((f) => !f.archived_at || d.feature === f.id)
            .map((f) => (
              <option key={f.id} value={f.id}>
                {f.title}
              </option>
            ))}
        </select>
        {d.state === "pending" && d.manual && (
          <button disabled={start.busy} onClick={() => start.act(() => api.startWorkItem(d.id))}>
            {t("workflows.run")}
          </button>
        )}
        {primary && (
          <button onClick={() => h.go("runs", { delivery: d.id, selected: primary })}>{t("hub.runs")}</button>
        )}
      </div>
      {primary && <Trace run={primary} except="roadmap" />}
    </div>
  );
}
function FeatureDetail({ feature: f }: { feature: Feature }) {
  const { t } = useTranslation(),
    h = useHub(),
    { change, busy } = useChange();
  const { deliveries, pending, dependencies, rows, verified, total, done, runs, plans } = progress(h, f);
  const gaps = [
    ...pending.map((d) => d.title),
    ...dependencies.map((d) => d.title),
    ...plans.filter((p) => p.status !== "completed").map((p) => p.title),
    ...runs.filter((r) => !r.ended).map((r) => r.name),
    ...rows.filter((r) => !r.row.verified).map((r) => r.row.key),
  ];
  const summary = [...new Set(gaps)].join(", ") || t("hub.none");
  const mounted = useMounted();
  const complete = async () => {
    if (
      !f.completed_at &&
      !(await ask(
        t("hub.confirm", {
          title: f.title,
          open: summary,
          verified: rows.length ? verified + "/" + rows.length : t("hub.unknown"),
        }),
        { kind: "warning" },
      ))
    )
      return;
    if (mounted.current) change({ kind: "complete", id: f.id, value: !f.completed_at });
  };
  return (
    <div className="hub-section">
      <h2>{f.title}</h2>
      <p>{f.description}</p>
      <p>
        P{f.priority} · {t("hub." + lane(f))}
        {f.milestone && " · " + h.milestones.find((m) => m.id === f.milestone)?.title} {f.starts}{" "}
        {f.target && " → " + f.target}
      </p>
      <Progress feature={f} />
      <div>
        {t("hub.outstanding")} · {summary}
      </div>
      {!rows.length && (
        <p className="muted">
          {t("hub.verified")} · {t("hub.unknown")}
        </p>
      )}
      {!!total && <progress value={done} max={total} />}
      <div className="hub-tools">
        {f.dependencies.map((id) => (
          <button key={id} onClick={() => h.go("roadmap", { selected: id })}>
            ← {h.features.find((x) => x.id === id)?.title}
          </button>
        ))}
      </div>
      <div className="hub-tools">
        {!f.archived_at && (
          <>
            <button onClick={() => h.update({ selected: "edit:" + f.id })}>{t("workflows.edit")}</button>
            <button disabled={busy} onClick={() => void complete().catch(h.onError)}>
              {t(f.completed_at ? "hub.reopen" : "hub.complete")}
            </button>
            <button className="primary" onClick={() => h.start(undefined, f)}>
              {t("hub.start")}
            </button>
          </>
        )}
        <button
          disabled={busy}
          onClick={() =>
            change({ kind: "archive", id: f.id, value: !f.archived_at }, () => h.update({ selected: undefined }))
          }
        >
          {t(f.archived_at ? "hub.restore" : "hub.archive")}
        </button>
      </div>
      <h2>{t("overview.deliveries")}</h2>
      {!f.archived_at && (
        <select
          value=""
          disabled={busy}
          aria-label={t("hub.link")}
          onChange={(e) => change({ kind: "link", delivery: e.target.value, feature: f.id })}
        >
          <option value="" disabled>
            {t("hub.link")}
          </option>
          {h.deliveries
            .filter((d) => !d.feature)
            .map((d) => (
              <option key={d.id} value={d.id}>
                {d.title}
              </option>
            ))}
        </select>
      )}
      {deliveries.map((d) => (
        <DeliveryRow key={d.id} delivery={d} />
      ))}
    </div>
  );
}

export default function Roadmap() {
  const { t } = useTranslation(),
    h = useHub(),
    { features, milestones, filter: q, update } = h;
  const { busy, change } = useChange();
  const visible = features.filter(
    (f) =>
      !!f.archived_at === (q.status === "archived") &&
      matches(q.search, f.title, f.description) &&
      (!q.status || q.status === "archived" || q.status === lane(f) || (q.status === "active" && !f.completed_at)),
  );
  const selected = q.selected ?? "",
    [mode, id] = selected.split(":");
  const close = () => update({ selected: mode === "edit" ? id : undefined });
  const select = (selected: string) => update({ selected });
  const selectedFeature = features.find((f) => f.id === selected);
  const due = (f: Feature) => f.target ?? milestones.find((m) => m.id === f.milestone)?.target;
  const timeline = [
    ...visible.map((f) => ({ date: due(f), id: f.id, title: f.title })),
    ...milestones
      .filter((m) => matches(q.search, m.title))
      .map((m) => ({ date: m.target, id: "milestone:" + m.id, title: "◆ " + m.title })),
  ].sort((a, b) => (a.date ?? "z").localeCompare(b.date ?? "z"));
  return (
    <>
      <div className="hub-tools">
        <Views options={["board", "timeline", "dependencies", "deliveries"]} />
        <button onClick={() => select("milestone")}>+ {t("hub.milestone")}</button>
      </div>
      {selected ? (
        <article key={selected} className="hub-sheet">
          <button className="hub-close" onClick={close}>
            {t("board.close")}
          </button>
          {selectedFeature ? (
            <FeatureDetail feature={selectedFeature} />
          ) : ["edit", "new", "milestone"].includes(mode) ? (
            <Editor
              feature={features.find((f) => f.id === id)}
              milestone={milestones.find((m) => m.id === id)}
              isMilestone={mode === "milestone"}
              close={close}
            />
          ) : (
            <p>{t("overview.loading")}</p>
          )}
          {mode === "milestone" && id && (
            <button className="danger" disabled={busy} onClick={() => change({ kind: "remove_milestone", id }, close)}>
              {t("workflows.delete")}
            </button>
          )}
        </article>
      ) : (
        <>
          <Search feature={q.view === "deliveries"}>
            <Select
              field="status"
              options={
                q.view === "deliveries"
                  ? ["unassigned", "pending", "working", "finished"]
                  : ["active", ...positions, "completed", "archived"]
              }
            />
          </Search>
          {q.view === "deliveries" ? (
            h.deliveries
              .filter(
                (d) =>
                  matches(q.search, d.title) &&
                  (!q.feature || q.feature === d.feature) &&
                  (!q.status || q.status === d.state || (q.status === "unassigned" && !d.feature)),
              )
              .map((d) => <DeliveryRow key={d.id} delivery={d} />)
          ) : q.view === "timeline" ? (
            <div className="hub-timeline">
              {timeline.map((x) => (
                <button key={x.id} onClick={() => select(x.id)}>
                  <time>{x.date ?? "—"}</time>
                  {x.title}
                </button>
              ))}
            </div>
          ) : q.view === "dependencies" ? (
            <Graph
              items={visible.map((f) => ({
                id: f.id,
                label: f.title,
                dependencies: f.dependencies,
                done: !!f.completed_at,
              }))}
              select={select}
            />
          ) : (
            <div className="hub-board">
              {[...positions, "completed"].map((position) => {
                const column = visible.filter((f) => lane(f) === position);
                return (
                  <section key={position}>
                    <h2>
                      {t("hub." + position)} <span className="muted">{column.length}</span>
                    </h2>
                    {column.map((f, i) => (
                      <div className="hub-card" key={f.id}>
                        <button onClick={() => select(f.id)}>
                          <small>
                            P{f.priority}
                            {due(f) && " · " + due(f)}
                          </small>
                          <strong>{f.title}</strong>
                          <Progress feature={f} />
                        </button>
                        {!f.archived_at && !f.completed_at && (
                          <div className="hub-order">
                            <select
                              aria-label={t("hub.position")}
                              disabled={busy}
                              value={f.position}
                              onChange={(e) => change({ kind: "move", id: f.id, position: e.target.value as Position })}
                            >
                              {positions.map((x) => (
                                <option key={x} value={x}>
                                  {t("hub." + x)}
                                </option>
                              ))}
                            </select>
                            <button
                              disabled={busy || !i}
                              aria-label={t("hub.up")}
                              onClick={() =>
                                change({ kind: "move", id: f.id, position: f.position, before: column[i - 1].id })
                              }
                            >
                              ↑
                            </button>
                            <button
                              disabled={busy || i === column.length - 1}
                              aria-label={t("hub.down")}
                              onClick={() =>
                                change({ kind: "move", id: f.id, position: f.position, before: column[i + 2]?.id })
                              }
                            >
                              ↓
                            </button>
                          </div>
                        )}
                      </div>
                    ))}
                  </section>
                );
              })}
            </div>
          )}
        </>
      )}
    </>
  );
}
