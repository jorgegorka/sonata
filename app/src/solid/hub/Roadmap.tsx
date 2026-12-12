import { t } from "../i18n";
import { ask } from "@tauri-apps/plugin-dialog";
import { useProjectApi } from "../context";
import { createAction } from "../actions";
import type { Change, Delivery, Feature, Milestone, Position } from "../../hub/types";
import { matches, requirements, Search, Select, Status, Trace, useHub, useMounted, Views, type Hub } from "./shared";
import { lazy, Show, untrack } from "solid-js";
const Graph = lazy(() => import("./Graph"));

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
export function Progress(props: { feature: Feature }) {
  const hub = useHub();
  return <>{content()}</>;
  function content() {
    const { deliveries, pending, dependencies, rows, verified, done, total } = progress(hub, props.feature);
    return (
      <span class="hub-progress">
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
          <span class="warning-text">
            {t("hub.depends")} · {dependencies.map((d) => d.title).join(", ")}
          </span>
        )}
      </span>
    );
  }
}
function useChange() {
  const api = useProjectApi(),
    _hub = useHub(),
    { busy, act } = createAction(_hub.onError);
  const change = (value: Change, after?: (id: string) => void) =>
    act(async () => {
      const id = await api.changeRoadmap(value);
      _hub.reload();
      after?.(id);
    });
  return { busy, change };
}
function Editor(props: { feature?: Feature; milestone?: Milestone; isMilestone: boolean; close: () => void }) {
  const _hub2 = useHub(),
    { change, busy } = useChange();
  // Snapshot the options with the draft. A Hub refresh must not replace the
  // selected milestone or recreate checked dependencies halfway through an edit.
  const { features, milestones } = untrack(() => ({ features: _hub2.features, milestones: _hub2.milestones }));
  const source = props.feature ?? props.milestone;
  function save(event: SubmitEvent & { currentTarget: HTMLFormElement }) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const get = (name: string) => String(data.get(name) ?? "").trim();
    const common = { id: source?.id, title: get("title"), target: get("target") || null };
    if (props.isMilestone) change({ kind: "milestone", ...common }, props.close);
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
        (id) => _hub2.update({ selected: id }),
      );
  }
  return (
    <form class="hub-form" onSubmit={save}>
      <h2>{t(props.isMilestone ? "hub.milestone" : props.feature ? "workflows.edit" : "hub.new")}</h2>
      <label>
        {t("hub.title")}
        <input autofocus name="title" defaultValue={source?.title} required pattern=".*\S.*" />
      </label>
      {!props.isMilestone && (
        <>
          <label>
            {t("hub.description")}
            <textarea name="description" rows={3} defaultValue={props.feature?.description} />
          </label>
          <div class="hub-tools">
            <label>
              {t("hub.priority")}
              <select name="priority" value={props.feature?.priority ?? 2}>
                {[1, 2, 3, 4].map((n) => (
                  <option value={n}>P{n}</option>
                ))}
              </select>
            </label>
            <label>
              {t("hub.position")}
              <select name="position" value={props.feature?.position ?? "next"}>
                {positions.map((x) => (
                  <option value={x}>{t("hub." + x)}</option>
                ))}
              </select>
            </label>
            <label>
              {t("hub.milestone")}
              <select name="milestone" value={props.feature?.milestone ?? ""}>
                <option value="">—</option>
                {milestones.map((m) => (
                  <option value={m.id}>{m.title}</option>
                ))}
              </select>
            </label>
          </div>
          <label>
            {t("hub.starts")}
            <input type="date" name="starts" defaultValue={props.feature?.starts ?? ""} />
          </label>
        </>
      )}
      <label>
        {t("hub.target")}
        <input type="date" name="target" defaultValue={source?.target ?? ""} />
      </label>
      {!props.isMilestone && features.some((f) => f.id !== props.feature?.id) && (
        <fieldset>
          <legend>{t("hub.dependencies")}</legend>
          {features
            .filter((f) => f.id !== props.feature?.id && (!f.archived_at || props.feature?.dependencies.includes(f.id)))
            .map((f) => (
              <label>
                <input
                  type="checkbox"
                  name="dependencies"
                  value={f.id}
                  defaultChecked={props.feature?.dependencies.includes(f.id)}
                />

                {f.title}
              </label>
            ))}
        </fieldset>
      )}
      <div class="hub-tools">
        <button class="primary" disabled={busy()}>
          {t("lessons.save")}
        </button>
        <button type="button" disabled={busy()} onClick={props.close}>
          {t("lessons.cancel")}
        </button>
      </div>
    </form>
  );
}
function DeliveryRow(props: { delivery: Delivery }) {
  const api = useProjectApi(),
    h = useHub(),
    { change, busy } = useChange();
  const start = createAction(h.onError);
  return <>{content()}</>;
  function content() {
    const primary = props.delivery.run ?? h.runs.find((r) => r.delivery === props.delivery.id && !r.parent)?.id;
    return (
      <div class="hub-line">
        <strong>{props.delivery.title}</strong> · <Status value={props.delivery.outcome ?? props.delivery.state} />
        <div class="hub-tools">
          <select
            aria-label={t("hub.feature")}
            disabled={busy()}
            value={props.delivery.feature ?? ""}
            onChange={(e) =>
              change({ kind: "link", delivery: props.delivery.id, feature: e.currentTarget.value || null })
            }
          >
            <option value="">{t("hub.unassigned")}</option>
            {h.features
              .filter((f) => !f.archived_at || props.delivery.feature === f.id)
              .map((f) => (
                <option value={f.id}>{f.title}</option>
              ))}
          </select>
          {props.delivery.state === "pending" && props.delivery.manual && (
            <button disabled={start.busy()} onClick={() => start.act(() => api.startWorkItem(props.delivery.id))}>
              {t("workflows.run")}
            </button>
          )}
          {primary && (
            <button onClick={() => h.go("runs", { delivery: props.delivery.id, selected: primary })}>
              {t("hub.runs")}
            </button>
          )}
        </div>
        {primary && <Trace run={primary} except="roadmap" />}
      </div>
    );
  }
}
function FeatureDetail(props: { feature: Feature }) {
  const h = useHub(),
    { change, busy } = useChange();
  const { deliveries, pending, dependencies, rows, verified, total, done, runs, plans } = progress(h, props.feature);
  const gaps = [
    ...pending.map((d) => d.title),
    ...dependencies.map((d) => d.title),
    ...plans.filter((p) => p.status !== "completed").map((p) => p.title),
    ...runs.filter((r) => !r.ended).map((r) => r.name),
    ...rows.filter((r) => !r.row.verified).map((r) => r.row.key),
  ];

  const summary = [...new Set(gaps)].join(", ") || t("hub.none");
  const mounted = useMounted();
  return <>{content()}</>;
  function content() {
    const complete = async () => {
      if (
        !props.feature.completed_at &&
        !(await ask(
          t("hub.confirm", {
            title: props.feature.title,
            open: summary,
            verified: rows.length ? verified + "/" + rows.length : t("hub.unknown"),
          }),
          { kind: "warning" },
        ))
      )
        return;
      if (mounted.current) change({ kind: "complete", id: props.feature.id, value: !props.feature.completed_at });
    };
    return (
      <div class="hub-section">
        <h2>{props.feature.title}</h2>
        <p>{props.feature.description}</p>
        <p>
          P{props.feature.priority} · {t("hub." + lane(props.feature))}
          {props.feature.milestone && " · " + h.milestones.find((m) => m.id === props.feature.milestone)?.title}{" "}
          {props.feature.starts} {props.feature.target && " → " + props.feature.target}
        </p>
        <Progress feature={props.feature} />
        <div>
          {t("hub.outstanding")} · {summary}
        </div>
        {!rows.length && (
          <p class="muted">
            {t("hub.verified")} · {t("hub.unknown")}
          </p>
        )}
        {!!total && <progress value={done} max={total} />}
        <div class="hub-tools">
          {props.feature.dependencies.map((id) => (
            <button onClick={() => h.go("roadmap", { selected: id })}>
              ← {h.features.find((x) => x.id === id)?.title}
            </button>
          ))}
        </div>
        <div class="hub-tools">
          {!props.feature.archived_at && (
            <>
              <button onClick={() => h.update({ selected: "edit:" + props.feature.id })}>{t("workflows.edit")}</button>
              <button disabled={busy()} onClick={() => void complete().catch(h.onError)}>
                {t(props.feature.completed_at ? "hub.reopen" : "hub.complete")}
              </button>
              <button class="primary" onClick={() => h.start(undefined, props.feature)}>
                {t("hub.start")}
              </button>
            </>
          )}
          <button
            disabled={busy()}
            onClick={() =>
              change({ kind: "archive", id: props.feature.id, value: !props.feature.archived_at }, () =>
                h.update({ selected: undefined }),
              )
            }
          >
            {t(props.feature.archived_at ? "hub.restore" : "hub.archive")}
          </button>
        </div>
        <h2>{t("overview.deliveries")}</h2>
        {!props.feature.archived_at && (
          <select
            value=""
            disabled={busy()}
            aria-label={t("hub.link")}
            onChange={(e) => change({ kind: "link", delivery: e.currentTarget.value, feature: props.feature.id })}
          >
            <option value="" disabled>
              {t("hub.link")}
            </option>
            {h.deliveries
              .filter((d) => !d.feature)
              .map((d) => (
                <option value={d.id}>{d.title}</option>
              ))}
          </select>
        )}
        {deliveries.map((d) => (
          <DeliveryRow delivery={d} />
        ))}
      </div>
    );
  }
}

export default function Roadmap() {
  const h = useHub();
  const { busy, change } = useChange();
  function editKey() {
    const key = h.filter.selected;
    return key && ["edit", "new", "milestone"].includes(key.split(":")[0]) ? key : undefined;
  }
  const search = (
    <Search feature={h.filter.view === "deliveries"}>
      <Select
        field="status"
        options={
          h.filter.view === "deliveries"
            ? ["unassigned", "pending", "working", "finished"]
            : ["active", ...positions, "completed", "archived"]
        }
      />
    </Search>
  );
  return (
    <>
      <div class="hub-tools">
        <Views options={["board", "timeline", "dependencies", "deliveries"]} />
        <button onClick={() => h.update({ selected: "milestone" })}>+ {t("hub.milestone")}</button>
      </div>
      {!h.filter.selected && search}
      <Show keyed when={editKey()} fallback={content()}>
        {(key) => {
          const [mode, id] = key.split(":");
          const close = () => h.update({ selected: mode === "edit" ? id : undefined });
          const feature = untrack(() => h.features.find((f) => f.id === id));
          const milestone = untrack(() => h.milestones.find((m) => m.id === id));
          return (
            <article class="hub-sheet">
              <button class="hub-close" onClick={close}>
                {t("board.close")}
              </button>
              <Editor feature={feature} milestone={milestone} isMilestone={mode === "milestone"} close={close} />
              {mode === "milestone" && id && (
                <button
                  class="danger"
                  disabled={busy()}
                  onClick={() => change({ kind: "remove_milestone", id }, close)}
                >
                  {t("workflows.delete")}
                </button>
              )}
            </article>
          );
        }}
      </Show>
    </>
  );
  function content() {
    const { features, milestones, filter: q, update } = h;
    const visible = features.filter(
      (f) =>
        !!f.archived_at === (q.status === "archived") &&
        matches(q.search, f.title, f.description) &&
        (!q.status || q.status === "archived" || q.status === lane(f) || (q.status === "active" && !f.completed_at)),
    );
    const selected = q.selected ?? "";
    const close = () => update({ selected: undefined });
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
        {selected ? (
          <article class="hub-sheet">
            <button class="hub-close" onClick={close}>
              {t("board.close")}
            </button>
            {selectedFeature ? <FeatureDetail feature={selectedFeature} /> : <p>{t("overview.loading")}</p>}
          </article>
        ) : (
          <>
            {q.view === "deliveries" ? (
              h.deliveries
                .filter(
                  (d) =>
                    matches(q.search, d.title) &&
                    (!q.feature || q.feature === d.feature) &&
                    (!q.status || q.status === d.state || (q.status === "unassigned" && !d.feature)),
                )
                .map((d) => <DeliveryRow delivery={d} />)
            ) : q.view === "timeline" ? (
              <div class="hub-timeline">
                {timeline.map((x) => (
                  <button onClick={() => select(x.id)}>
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
              <div class="hub-board">
                {[...positions, "completed"].map((position) => {
                  const column = visible.filter((f) => lane(f) === position);
                  return (
                    <section>
                      <h2>
                        {t("hub." + position)} <span class="muted">{column.length}</span>
                      </h2>
                      {column.map((f, i) => (
                        <div class="hub-card">
                          <button onClick={() => select(f.id)}>
                            <small>
                              P{f.priority}
                              {due(f) && " · " + due(f)}
                            </small>
                            <strong>{f.title}</strong>
                            <Progress feature={f} />
                          </button>
                          {!f.archived_at && !f.completed_at && (
                            <div class="hub-order">
                              <select
                                aria-label={t("hub.position")}
                                disabled={busy()}
                                value={f.position}
                                onChange={(e) =>
                                  change({ kind: "move", id: f.id, position: e.currentTarget.value as Position })
                                }
                              >
                                {positions.map((x) => (
                                  <option value={x}>{t("hub." + x)}</option>
                                ))}
                              </select>
                              <button
                                disabled={busy() || !i}
                                aria-label={t("hub.up")}
                                onClick={() =>
                                  change({
                                    kind: "move",
                                    id: f.id,
                                    position: f.position,
                                    before: column[i - 1].id,
                                  })
                                }
                              >
                                ↑
                              </button>
                              <button
                                disabled={busy() || i === column.length - 1}
                                aria-label={t("hub.down")}
                                onClick={() =>
                                  change({
                                    kind: "move",
                                    id: f.id,
                                    position: f.position,
                                    before: column[i + 2]?.id,
                                  })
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
}
