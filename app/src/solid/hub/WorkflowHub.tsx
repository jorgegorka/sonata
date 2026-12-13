import { createEffect, onSettled, Loading } from "solid-js";
import { lazy, createSignal, untrack, Show } from "solid-js";
import { t } from "../i18n";
import { ofOtherProject, type SessionView, type WorkItem } from "../../api";
import { NEW_DELIVERY_ROUTE } from "../../delivery";
import { useProjectApi } from "../context";
import WorkflowsView, { type Props as Catalogue } from "../WorkflowsView";
import ProjectOverview from "../ProjectOverview";
import WorkItemForm, { type TaskCreation } from "../WorkItemForm";
import { Icon, PageHeader, type IconName } from "../ui";
import { DateTime, Feedback, HubContext, matches, pages, Search, Status, useRead, type Hub, type Page } from "./shared";
import type { Filter, HubData, Roadmap as RoadmapData } from "../../hub/types";
const Runs = lazy(() => import("./Runs"));
const Roadmap = lazy(() => import("./Roadmap"));
const Specifications = lazy(() => import("./Specifications"));
const Plans = lazy(() => import("./Plans"));
const Lessons = lazy(async () => ({ default: (await import("./Quality")).Lessons }));
const Reviews = lazy(async () => ({ default: (await import("./Quality")).Reviews }));
import Dashboard from "./Dashboard";
import "../../hub/hub.css";

interface Props extends Omit<Catalogue, "onRun"> {
  entry: { kind: "overview" } | { kind: "workflows"; definitions?: boolean };
  projectName?: string;
  sessions: SessionView[];
  onError: (e: unknown) => void;
  onBoard: () => void;
  onOpenTask: (item: WorkItem) => void;
  onDeliverySetup: () => void;
}
const icons: Record<Page, IconName> = {
  dashboard: "overview",
  roadmap: "board",
  specs: "task",
  plans: "dependency",
  runs: "play",
  reviews: "review",
  lessons: "skill",
  definitions: "workflow",
};
const empty: HubData = { runs: [], specs: [], reviews: [], plans: [] };
const blank: RoadmapData = { features: [], milestones: [], deliveries: [] };
const initial = (entry: Props["entry"]) =>
  entry.kind === "workflows" && entry.definitions ? "definitions" : "dashboard";

export default function WorkflowHub(props: Props) {
  const api = useProjectApi();

  const [page, setPage] = createSignal<Page>(untrack(() => initial(props.entry)));
  const [filters, setFilters] = createSignal<Partial<Record<Page, Filter>>>({});
  const [trail, setTrail] = createSignal<{ page: Page; filter: Filter }[]>([]);
  const [creation, setCreation] = createSignal<TaskCreation | null>(null);
  const [revision, setRevision] = createSignal(0);
  const reload = () => setRevision((n) => n + 1);
  const state = useRead(
    () => api.projectId ?? "",
    () => revision(),
    () => Promise.all([api.projectHub(), api.projectRoadmap()]),
  );

  createEffect(
    () => props.entry,
    (entry) => {
      setPage(initial(entry));
      setTrail([]);
      setCreation(null);
    },
  );
  onSettled(() => {
    let live = true,
      stop: (() => void) | undefined,
      timer: ReturnType<typeof setTimeout> | undefined;
    api
      .onUiEvent((event) => {
        if (
          !ofOtherProject(event, api.projectId) &&
          ["work_items_changed", "workflow_run_changed", "orchestration_changed", "workflows_changed"].includes(
            event.type,
          )
        ) {
          timer ??= setTimeout(() => {
            timer = undefined;
            if (live) reload();
          }, 220);
        }
      })
      .then((fn) => {
        if (live) stop = fn;
        else fn();
      })
      .catch((e) => {
        if (live) props.onError(e);
      });
    return () => {
      live = false;
      stop?.();
      clearTimeout(timer);
    };
  });
  const filter = () => filters()[page()] ?? {};
  function go(next: Page, query?: Filter) {
    if (query) {
      setTrail((old) => [...old.slice(-15), { page: page(), filter: filter() }]);
      setFilters((old) => ({ ...old, [next]: query }));
    } else setTrail([]);
    setPage(next);
  }
  function back() {
    const prev = trail()[trail().length - 1];
    setFilters((old) => ({ ...old, [prev.page]: prev.filter }));
    setPage(prev.page);
    setTrail(trail().slice(0, -1));
  }
  const start: Hub["start"] = (workflow, feature, files) => {
    if (!props.workflows.length) {
      go("definitions");
      return;
    }
    const id = workflow ?? props.workflows.find((w) => w.name === NEW_DELIVERY_ROUTE)?.id ?? props.workflows[0].id;
    setCreation({
      id: 1,
      workflowOnly: true,
      executor: { kind: "workflow", id },
      feature: feature?.id,
      title: feature?.title,
      instructions: feature?.description || feature?.title,
      files,
    });
  };
  const update = (patch: Filter) =>
    setFilters((old) => ({ ...old, [page()]: { ...filter(), offset: 0, selected: undefined, ...patch } }));
  const hub: Hub = {
    get sessions() {
      return props.sessions.filter((s) => !s.archived_at);
    },
    get bots() {
      return props.bots;
    },
    get workflows() {
      return props.workflows;
    },
    get filter() {
      return filter();
    },
    get revision() {
      return revision();
    },
    go,
    start,
    update,
    reload,
    onError: props.onError,
    onOpenTask: props.onOpenTask,
    get runs() {
      return (state.data?.[0] ?? empty).runs;
    },
    get specs() {
      return (state.data?.[0] ?? empty).specs;
    },
    get reviews() {
      return (state.data?.[0] ?? empty).reviews;
    },
    get plans() {
      return (state.data?.[0] ?? empty).plans;
    },
    get deliveries() {
      return (state.data?.[1] ?? blank).deliveries;
    },
    get features() {
      return (state.data?.[1] ?? blank).features;
    },
    get milestones() {
      return (state.data?.[1] ?? blank).milestones;
    },
  };
  const add = (
    <button class="primary" onClick={() => go("roadmap", { selected: "new" })}>
      <Icon name="plus" />
      {t("hub.new")}
    </button>
  );

  const run = (
    <button onClick={() => start()}>
      <Icon name="play" />
      {t("hub.start")}
    </button>
  );

  return (
    <HubContext value={hub}>
      <Loading>
        <div class="workflow-hub">
          <nav aria-label={t("sidebar.workflows")} class="hub-nav">
            <strong>{t("sidebar.workflows")}</strong>
            {pages.map((key) => (
              <button aria-current={page() === key ? "page" : undefined} onClick={() => go(key)}>
                <Icon name={icons[key]} />
                {t("hub." + key)}
              </button>
            ))}
            <select
              aria-label={t("sidebar.workflows")}
              value={page()}
              onChange={(e) => go(e.currentTarget.value as Page)}
            >
              {pages.map((key) => (
                <option value={key}>{t("hub." + key)}</option>
              ))}
            </select>
          </nav>
          <div class="hub-content">
            {!!trail().length && (
              <button class="hub-back link-button" onClick={back}>
                <Icon name="back" />
                {t("hub." + trail()[trail().length - 1].page)}
              </button>
            )}
            {state.error != null && <Feedback {...state} />}
            {page() === "dashboard" ? (
              <ProjectOverview
                {...props}
                onWorkflows={() => go("definitions")}
                onNew={() => start()}
                activePlanIds={hub.plans
                  .filter((p) => p.controlled && p.delivery && p.status !== "completed" && p.status !== "cancelled")
                  .map((p) => p.id)}
                actions={add}
                dashboard={
                  <Show when={!!state.data} fallback={state.error ? <></> : <Feedback {...state} />}>
                    <Dashboard />
                  </Show>
                }
              />
            ) : page() === "definitions" ? (
              <>
                <Search feature={false} />
                <WorkflowsView
                  {...props}
                  workflows={props.workflows.filter((w) => matches(filter().search, w.name, w.when_to_use))}
                  onRun={(id) => start(id)}
                  summary={(w) => {
                    const runs = hub.runs.filter((r) => r.workflow === w.id);
                    return (
                      <div class="hub-tools">
                        <button onClick={() => go("runs", { workflow: w.id })}>
                          {t("hub.runs")} · {runs.length}
                        </button>
                        <span>
                          {t("hub.active")} · {runs.filter((r) => !r.ended).length}
                        </span>
                        <DateTime date={runs[0]?.started} />
                        {runs.slice(0, 3).map((r) => (
                          <Status value={r.status} />
                        ))}
                      </div>
                    );
                  }}
                />
              </>
            ) : (
              <section class="page hub-page">
                <PageHeader
                  title={t("hub." + page())}
                  actions={page() === "roadmap" ? add : page() === "runs" ? run : undefined}
                />

                {page() === "runs" ? (
                  <Runs />
                ) : page() === "roadmap" ? (
                  <Roadmap />
                ) : page() === "specs" ? (
                  <Specifications />
                ) : page() === "plans" ? (
                  <Plans />
                ) : page() === "reviews" ? (
                  <Reviews />
                ) : (
                  <Lessons />
                )}
              </section>
            )}
          </div>
          {creation() && (
            <WorkItemForm
              creation={creation()!}
              bots={props.bots}
              siblings={[]}
              onClose={() => setCreation(null)}
              onSaved={(item) => {
                const feature = creation()?.feature;
                setCreation(null);
                reload();
                if (item.workflow_run_id) go("runs", { selected: item.workflow_run_id });
                else go("roadmap", item.id && feature ? { selected: feature } : { view: "deliveries" });
              }}
            />
          )}
        </div>
      </Loading>
    </HubContext>
  );
}
