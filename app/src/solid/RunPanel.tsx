import { createSignal, createMemo, createUniqueId, lazy, Loading, onSettled, Show } from "solid-js";
import type { BotView, RunGlance, RunView, Visit } from "../api";
import type { DrawerShow } from "../drawer";
import { runMapState } from "../workflows";
import { useProjectApi } from "./context";
import { createRead, subscribe } from "./resources";
import { t } from "./i18n";
import WorkflowPause, { StopRun } from "./WorkflowPause";

const WorkflowMap = lazy(() => import("./WorkflowMap"));

export default function RunPanel(props: {
  glance: RunGlance;
  bots: BotView[];
  headline: boolean;
  onShow: (next: DrawerShow) => void;
  onError: (e: unknown) => void;
  archivedMembers?: string[];
}) {
  const api = useProjectApi();
  const mapId = createUniqueId();
  const [expanded, setExpanded] = createSignal(false);
  const [view, setView] = createSignal<RunView | null>(null);
  const read = createRead(() => api.getWorkflowRun(props.glance.run_id), setView, props.onError);
  onSettled(() => {
    void read.refresh();
    return subscribe(
      api.onUiEvent,
      (event) => {
        if (event.type === "workflow_run_changed" && event.run_id === props.glance.run_id) void read.refresh();
      },
      props.onError,
    );
  });
  const state = createMemo(() => {
    const run = view();
    if (run && expanded()) return runMapState(run.run.def, run.visits, run.overrides);
  });
  function openStep(stepId: string) {
    let latest: Visit | null = null;
    for (const visit of view()?.visits ?? []) {
      if (visit.step_id === stepId && visit.session_id && (!latest || visit.ord > latest.ord)) latest = visit;
    }
    const id = latest?.session_id;
    if (id && (!props.archivedMembers || props.archivedMembers.includes(id))) props.onShow({ kind: "session", id });
  }
  return (
    <Show when={view() || ["paused", "running"].includes(props.glance.status)}>
      <section class="drawer-run">
        <div class="drawer-run-controls">
          <button
            aria-expanded={expanded() ? "true" : "false"}
            aria-controls={mapId}
            onClick={() => setExpanded((old) => !old)}
          >
            {t(expanded() ? "board.workflowHide" : "board.workflowShow")}
          </button>
          {!props.archivedMembers && props.glance.status === "running" && (
            <StopRun glance={props.glance} onError={props.onError} />
          )}
        </div>
        {!props.archivedMembers && props.glance.status === "paused" && (
          <WorkflowPause glance={props.glance} onError={props.onError} headline={props.headline} />
        )}
        <div id={mapId} hidden={!expanded()}>
          <Show when={expanded() && view()}>
            {(current) => (
              <div class="drawer-run-map">
                <Loading>
                  <WorkflowMap def={current().run.def} bots={props.bots} state={state()} onOpenStep={openStep} />
                </Loading>
              </div>
            )}
          </Show>
        </div>
      </section>
    </Show>
  );
}
