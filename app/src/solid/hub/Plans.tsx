import { createSignal } from "solid-js";
import { t } from "../i18n";
import { useProjectApi } from "../context";
import PartsPanel from "../PartsPanel";
import {
  byDate,
  DateTime,
  featureOf,
  Feedback,
  Markdown,
  matches,
  Records,
  Result,
  Search,
  Select,
  Status,
  Trace,
  useHub,
  useRead,
  Views,
} from "./shared";
import type { Plan } from "../../hub/types";
import { lazy } from "solid-js";
const Graph = lazy(() => import("./Graph"));

export function PlanDetail(props: { plan: Plan }) {
  const h = useHub(),
    api = useProjectApi();
  const state = useRead(
    () => props.plan.id,
    () => h.revision,
    () => api.planDetail(props.plan.id),
  );
  const [focus, setFocus] = createSignal("");
  return <>{content()}</>;
  function content() {
    if (!state.data) return <Feedback {...state} />;
    const run = state.data;
    return (
      <>
        <h2>{run.title}</h2>
        <p>{run.goal}</p>
        <p>
          <Status value={props.plan.status} /> ·{" "}
          {t("overview.parts", { done: props.plan.done, total: props.plan.total })}
        </p>
        {props.plan.run && <Trace run={props.plan.run} except="plans" />}
        <Views options={["list", "dependencies"]} />
        {h.filter.view === "dependencies" && (
          <Graph
            items={run.tasks.map((task) => ({
              id: task.spec.key,
              label: task.spec.title,
              dependencies: task.spec.depends_on,
              done: task.state === "succeeded",
            }))}
            select={setFocus}
          />
        )}
        <PartsPanel
          showList={false}
          run={run}
          deliveryId={props.plan.delivery ?? undefined}
          onError={h.onError}
          onChanged={h.reload}
        />

        <ol class="hub-history">
          {run.tasks.map((task) => (
            <li>
              <details open={focus() === task.spec.key || undefined}>
                <summary>
                  {task.spec.key} · {task.spec.title} ·{" "}
                  {task.state === "waiting" ? t("orchestration.state.waiting") : <Status value={task.state} />}
                </summary>
                <p>{task.spec.instructions}</p>
                <ul>
                  {task.spec.acceptance_criteria.map((criterion) => (
                    <li>{criterion}</li>
                  ))}
                </ul>
                {!!task.spec.depends_on.length && (
                  <p>
                    {t("hub.dependencies")} · {task.spec.depends_on.join(", ")}
                  </p>
                )}
                {task.workflow_run_id && (
                  <button onClick={() => h.go("runs", { selected: task.workflow_run_id! })}>{t("hub.runs")}</button>
                )}
                {task.review && <p>{task.review}</p>}
                {task.result_message_id ? (
                  <Result id={task.result_message_id} />
                ) : (
                  task.result && <Markdown text={task.result} />
                )}
              </details>
            </li>
          ))}
        </ol>
        {run.final_report && <Markdown text={run.final_report} />}
        <Result id={run.final_message_id} />
      </>
    );
  }
}
export default function Plans() {
  const h = useHub();
  const search = (
    <Search>
      <Select field="status" options={["proposed", "approved", "running", "completed", "cancelled"]} />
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
    const selected = h.plans.find((p) => p.id === q.selected);
    const plans = h.plans
      .filter(
        (p) =>
          matches(q.search, p.title) &&
          (!q.feature || q.feature === featureOf(h, p.delivery)) &&
          (!q.status || p.status === q.status),
      )
      .sort(byDate);
    return (
      <>
        <Records
          rows={plans.map((p) => ({
            id: p.id,
            title: p.title,
            meta: (
              <>
                <Status value={p.status} /> · {t("overview.parts", { done: p.done, total: p.total })}
                <br />
                {p.phase && t("planReview." + p.phase)} <DateTime date={p.date} />
              </>
            ),
          }))}
          detail={selected && <PlanDetail plan={selected} />}
        />
      </>
    );
  }
}
