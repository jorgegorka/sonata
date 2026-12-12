import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ofOtherProject, type SessionView, type WorkItem } from "../api";
import { NEW_DELIVERY_ROUTE } from "../delivery";
import { useProjectApi } from "../projectContext";
import WorkflowsView, { type Props as Catalogue } from "../components/WorkflowsView";
import ProjectOverview from "../components/ProjectOverview";
import WorkItemForm, { type TaskCreation } from "../components/WorkItemForm";
import { Icon, PageHeader, type IconName } from "../components/ui";
import { DateTime, Feedback, HubContext, matches, pages, Search, Status, useRead, type Hub, type Page } from "./shared";
import type { Filter, HubData, Roadmap as RoadmapData } from "./types";
import Runs from "./Runs";
import Roadmap from "./Roadmap";
import Specifications from "./Specifications";
import Plans from "./Plans";
import { Lessons, Reviews } from "./Quality";
import Dashboard from "./Dashboard";
import "./hub.css";

interface Props extends Omit<Catalogue, "onRun"> {
  entry: { kind: "overview" } | { kind: "workflows"; definitions?: boolean };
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
  const api = useProjectApi(),
    { t } = useTranslation();
  const { entry, workflows, bots, onError } = props;
  const [page, setPage] = useState<Page>(initial(entry));
  const [filters, setFilters] = useState<Partial<Record<Page, Filter>>>({});
  const [trail, setTrail] = useState<{ page: Page; filter: Filter }[]>([]);
  const [creation, setCreation] = useState<TaskCreation | null>(null);
  const [revision, setRevision] = useState(0);
  const reload = () => setRevision((n) => n + 1);
  const state = useRead(api.projectId ?? "", revision, () => Promise.all([api.projectHub(), api.projectRoadmap()]));
  const [data, roadmap] = state.data ?? [];
  useEffect(() => {
    setPage(initial(entry));
    setTrail([]);
    setCreation(null);
  }, [entry]);
  useEffect(() => {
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
        if (live) onError(e);
      });
    return () => {
      live = false;
      stop?.();
      clearTimeout(timer);
    };
  }, [api, onError]);
  const filter = filters[page] ?? {};
  function go(next: Page, query?: Filter) {
    if (query) {
      setTrail((old) => [...old.slice(-15), { page, filter }]);
      setFilters((old) => ({ ...old, [next]: query }));
    } else setTrail([]);
    setPage(next);
  }
  function back() {
    const prev = trail[trail.length - 1];
    setFilters((old) => ({ ...old, [prev.page]: prev.filter }));
    setPage(prev.page);
    setTrail(trail.slice(0, -1));
  }
  const start: Hub["start"] = (workflow, feature, files) => {
    if (!workflows.length) {
      go("definitions");
      return;
    }
    const id = workflow ?? workflows.find((w) => w.name === NEW_DELIVERY_ROUTE)?.id ?? workflows[0].id;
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
    setFilters((old) => ({ ...old, [page]: { ...filter, offset: 0, selected: undefined, ...patch } }));
  const hub: Hub = {
    ...props,
    sessions: props.sessions.filter((s) => !s.archived_at),
    ...(data ?? empty),
    ...(roadmap ?? blank),
    go,
    start,
    filter,
    update,
    revision,
    reload,
  };
  const add = (
    <button className="primary" onClick={() => go("roadmap", { selected: "new" })}>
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
    <HubContext.Provider value={hub}>
      <div className="workflow-hub">
        <nav aria-label={t("sidebar.workflows")} className="hub-nav">
          <strong>{t("sidebar.workflows")}</strong>
          {pages.map((key) => (
            <button key={key} aria-current={page === key ? "page" : undefined} onClick={() => go(key)}>
              <Icon name={icons[key]} />
              {t("hub." + key)}
            </button>
          ))}
          <select aria-label={t("sidebar.workflows")} value={page} onChange={(e) => go(e.target.value as Page)}>
            {pages.map((key) => (
              <option key={key} value={key}>
                {t("hub." + key)}
              </option>
            ))}
          </select>
        </nav>
        <div className="hub-content">
          {!!trail.length && (
            <button className="hub-back link-button" onClick={back}>
              <Icon name="back" />
              {t("hub." + trail[trail.length - 1].page)}
            </button>
          )}
          {state.error != null && <Feedback {...state} />}
          {page === "dashboard" ? (
            <ProjectOverview
              {...props}
              onWorkflows={() => go("definitions")}
              onNew={() => start()}
              activePlanIds={hub.plans
                .filter((p) => p.controlled && p.delivery && p.status !== "completed" && p.status !== "cancelled")
                .map((p) => p.id)}
              actions={add}
              dashboard={state.data ? <Dashboard /> : state.error ? <></> : <Feedback {...state} />}
            />
          ) : page === "definitions" ? (
            <>
              <Search feature={false} />
              <WorkflowsView
                {...props}
                workflows={workflows.filter((w) => matches(filter.search, w.name, w.when_to_use))}
                onRun={(id) => start(id)}
                summary={(w) => {
                  const runs = hub.runs.filter((r) => r.workflow === w.id);
                  return (
                    <div className="hub-tools">
                      <button onClick={() => go("runs", { workflow: w.id })}>
                        {t("hub.runs")} · {runs.length}
                      </button>
                      <span>
                        {t("hub.active")} · {runs.filter((r) => !r.ended).length}
                      </span>
                      <DateTime date={runs[0]?.started} />
                      {runs.slice(0, 3).map((r) => (
                        <Status key={r.id} value={r.status} />
                      ))}
                    </div>
                  );
                }}
              />
            </>
          ) : (
            <section className="page hub-page" key={page}>
              <PageHeader
                title={t("hub." + page)}
                actions={page === "roadmap" ? add : page === "runs" ? run : undefined}
              />
              {page === "runs" ? (
                <Runs />
              ) : page === "roadmap" ? (
                <Roadmap />
              ) : page === "specs" ? (
                <Specifications />
              ) : page === "plans" ? (
                <Plans />
              ) : page === "reviews" ? (
                <Reviews />
              ) : (
                <Lessons />
              )}
            </section>
          )}
        </div>
        {creation && (
          <WorkItemForm
            creation={creation}
            bots={bots}
            siblings={[]}
            onClose={() => setCreation(null)}
            onSaved={(item) => {
              setCreation(null);
              reload();
              if (item.workflow_run_id) go("runs", { selected: item.workflow_run_id });
              else go("roadmap", item.id && creation.feature ? { selected: creation.feature } : { view: "deliveries" });
            }}
          />
        )}
      </div>
    </HubContext.Provider>
  );
}
