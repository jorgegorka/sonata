import { createMemo } from "solid-js";
import { t } from "./i18n";
import type { TFunction } from "i18next";
import {
  BaseEdge,
  EdgeLabelRenderer,
  getSmoothStepPath,
  Handle,
  MarkerType,
  PanOnScrollMode,
  Position,
  SolidFlow,
  useSolidFlow,
  type AriaLabelConfig,
  type Edge,
  type EdgeProps,
  type Node,
  type NodeProps,
} from "@dschz/solid-flow";
import "@dschz/solid-flow/style.css";
import "./flow.css";
import { createEffect, createStore, type Accessor } from "solid-js";
import type { GraphEdge } from "../workflows";
import type { BotView, WorkflowDef, WorkflowPos } from "../api";
import {
  BACK_SIDE,
  mapBounds,
  mapViewport,
  needsLayout,
  placeMissing,
  runMapState,
  stepCentre,
  tidy,
  toFlow,
  type FlowNodeData,
  type MapBox,
} from "../workflows";
import { Icon } from "./ui";

export interface StepNodeData extends FlowNodeData {
  visits?: number;
  current?: boolean;
  /** Sonata skipped the step's latest visit: a review the task asked to skip. */
  skipped?: boolean;
}
export type FlowNode = Node<StepNodeData>;

export interface ArrowData extends Record<string, unknown> {
  outcome?: string;
  onOutcome?: (text: string) => void;
  onSelect?: () => void;
}
export type ArrowEdge = Edge<ArrowData>;

export function laidOut(def: WorkflowDef): WorkflowDef {
  if (!needsLayout(def)) return def;
  return def.steps.every((s) => s.pos === null) ? tidy(def) : placeMissing(def);
}

export function arrowEdge(edge: GraphEdge, mark: "problem" | "taken" | null): ArrowEdge {
  const color = mark === "problem" ? "var(--error)" : mark === "taken" ? "var(--accent)" : "var(--wf-edge)";
  return {
    ...edge,
    type: "outcome",
    class: mark === "problem" ? "wf-problem" : mark === "taken" ? "wf-taken" : undefined,
    markerEnd: { type: MarkerType.ArrowClosed, color, width: 16, height: 16 },
  };
}

export function flowLabels(t: TFunction): Partial<AriaLabelConfig> {
  return {
    "node.a11yDescription.default": t("workflowEditor.a11yNode"),
    "node.a11yDescription.keyboardDisabled": t("workflowEditor.a11yNode"),
    "node.a11yDescription.ariaLiveMessage": ({ x, y }) => t("workflowEditor.a11yMoved", { x, y }),
    "edge.a11yDescription.default": t("workflowEditor.a11yEdge"),
    "controls.ariaLabel": t("workflowEditor.controls"),
    "controls.zoomIn.ariaLabel": t("workflowEditor.zoomIn"),
    "controls.zoomOut.ariaLabel": t("workflowEditor.zoomOut"),
    "controls.fitView.ariaLabel": t("workflowEditor.fitView"),
    "handle.ariaLabel": t("workflowEditor.handle"),
  };
}

function StartNode() {
  return (
    <div class="wf-node wf-end">
      {t("workflowEditor.start")}
      <Handle type="source" position={Position.Bottom} />
    </div>
  );
}

function DoneNode() {
  return (
    <div class="wf-node wf-end">
      <Handle type="target" position={Position.Top} />
      {t("workflowEditor.done")}
    </div>
  );
}

function StepNode(props: NodeProps<StepNodeData>) {
  const color = () => props.data.color || undefined;
  return (
    <div
      class={props.data.current ? "wf-node wf-step wf-current" : "wf-node wf-step"}
      style={{ "border-left-color": color() }}
    >
      <Handle type="target" position={Position.Top} />
      <span class="wf-step-name">{props.data.name.trim() || t("workflowEditor.unnamed")}</span>
      <span class="wf-step-bot" style={{ color: color() }}>
        {props.data.approval ? (
          <>
            <Icon name="person" />
            {t("workflowEditor.whoApproval")}
          </>
        ) : props.data.handle ? (
          `@${props.data.handle}`
        ) : props.data.role ? (
          t("workflowEditor.roleUnset")
        ) : (
          t("workflowEditor.noBot")
        )}
      </span>
      {props.data.visits ? (
        <span class="wf-visits" title={t("workflowEditor.visits", { n: props.data.visits })}>
          {t("workflowEditor.visitBadge", { n: props.data.visits })}
        </span>
      ) : null}
      {props.data.skipped ? <span class="wf-skipped">{t("board.visitSkipped")}</span> : null}
      <Handle type="source" position={Position.Bottom} />
    </div>
  );
}

function OutcomeEdge(props: EdgeProps<ArrowData>) {
  const back = () => props.targetY < props.sourceY;
  const path = createMemo(() =>
    getSmoothStepPath({
      sourceX: props.sourceX,
      sourceY: props.sourceY,
      sourcePosition: props.sourcePosition,
      targetX: props.targetX,
      targetY: props.targetY,
      targetPosition: props.targetPosition,
      borderRadius: 8,
      centerX: back() ? Math.max(props.sourceX, props.targetX) + BACK_SIDE : undefined,
    }),
  );
  const onOutcome = () => (props.selected ? props.data?.onOutcome : undefined);
  const keys = (e: KeyboardEvent & { currentTarget: HTMLInputElement }) => {
    if (e.key === "Enter" || e.key === "Escape") e.currentTarget.blur();
  };
  return (
    <>
      <BaseEdge id={props.id} path={path()[0]} markerEnd={props.markerEnd} interactionWidth={16} />
      {(onOutcome() || props.label) && (
        <EdgeLabelRenderer>
          <div
            class={onOutcome() ? "wf-edge-label editing nodrag nopan" : "wf-edge-label nodrag nopan"}
            style={{ transform: `translate(-50%, -50%) translate(${path()[1]}px, ${path()[2]}px)` }}
            onClick={props.data?.onSelect}
          >
            {onOutcome() ? (
              <input
                value={props.data?.outcome ?? ""}
                onInput={(e) => onOutcome()?.(e.currentTarget.value)}
                onKeyDown={keys}
                placeholder={t("workflowEditor.outcomePlaceholder")}
                aria-label={t("workflowEditor.outcome")}
                autofocus
              />
            ) : (
              props.label
            )}
          </div>
        </EdgeLabelRenderer>
      )}
    </>
  );
}

function MapView(props: { bounds: MapBox; focus: WorkflowPos | null }) {
  const { flow, commands } = useSolidFlow();
  createEffect(
    () => ({
      ready: flow.viewportInitialized,
      width: flow.width,
      height: flow.height,
      bounds: props.bounds,
      focus: props.focus,
    }),
    ({ ready, width, height, bounds, focus }) => {
      if (ready && width && height) void commands.setViewport(mapViewport(bounds, focus, { width, height }));
    },
  );
  return null;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** A row with its own copy of each nested object, so writes to the store never reach the workflow it came from. */
const ownRow = <T extends object>(row: T): T =>
  Object.fromEntries(Object.entries(row).map(([key, value]) => [key, isRecord(value) ? { ...value } : value])) as T;

/** Write `row` into the store's `current` row. Nested objects (data, position, marker) are updated in place: when one is
 * replaced in the same update that adds an arrow, the canvas keeps drawing the old one. */
function updateRow<T extends object>(current: T, row: T): T {
  const target = current as Record<string, unknown>;
  for (const [key, value] of Object.entries(ownRow(row))) {
    const nested = target[key];
    if (!isRecord(value) || !isRecord(nested)) {
      target[key] = value;
      continue;
    }
    for (const old of Object.keys(nested)) if (!(old in value)) delete nested[old];
    Object.assign(nested, value);
  }
  return current;
}

/** Keep measured dimensions and stable row identities while updating the business projection. */
export function canvasRows<T extends { id: string }>(source: Accessor<T[]>) {
  const [rows, setRows] = createStore<T[]>(source().map(ownRow));
  createEffect(source, (next) => {
    setRows((draft) => {
      const existing = new Map(draft.map((row) => [row.id, row]));
      const ordered = next.map((row) => {
        const current = existing.get(row.id);
        return current ? updateRow(current, row) : ownRow(row);
      });
      if (ordered.length !== draft.length || ordered.some((row, i) => draft[i] !== row))
        draft.splice(0, draft.length, ...ordered);
    });
  });
  return rows;
}

export const nodeTypes = { start: StartNode, done: DoneNode, step: StepNode };
export const edgeTypes = { outcome: OutcomeEdge };

interface Props {
  def: WorkflowDef;
  bots: BotView[];
  state?: ReturnType<typeof runMapState>;
  onOpenStep?: (stepId: string) => void;
}

export default function WorkflowMap(props: Props) {
  const laid = createMemo(() => laidOut(props.def));
  const bounds = createMemo(() => mapBounds(laid()));
  const current = () =>
    props.state ? Object.keys(props.state!.steps).find((id) => props.state!.steps[id].current) : undefined;
  const focus = () => (current() === undefined ? null : stepCentre(laid(), current()!));
  const flow = createMemo(() => {
    const { nodes, edges } = toFlow(laid(), props.bots, [], t);
    return {
      nodes: nodes.map((n): FlowNode => {
        const step = props.state?.steps[n.id];
        return step
          ? { ...n, data: { ...n.data, visits: step.visits, current: step.current, skipped: step.skipped } }
          : n;
      }),
      edges: edges.map((e) => arrowEdge(e, props.state?.taken.has(e.id) ? "taken" : null)),
    };
  });
  const nodes = canvasRows(() => flow().nodes);
  const edges = canvasRows(() => flow().edges);
  return (
    <div class={props.onOpenStep ? "wf-flow wf-map opens" : "wf-flow wf-map"}>
      <SolidFlow
        nodes={nodes}
        edges={edges}
        nodeTypes={nodeTypes}
        edgeTypes={edgeTypes}
        onNodeClick={({ node }) => {
          if (node.type === "step") props.onOpenStep?.(node.id);
        }}
        nodesDraggable={false}
        nodesConnectable={false}
        elementsSelectable={false}
        panOnScroll
        panOnScrollMode={PanOnScrollMode.Vertical}
        zoomOnScroll={false}
        zoomOnDoubleClick={false}
        translateExtent={[
          [bounds().x, bounds().y],
          [bounds().x + bounds().width, bounds().y + bounds().height],
        ]}
        minZoom={0.1}
        ariaLabelConfig={flowLabels(t)}
      >
        <MapView bounds={bounds()} focus={focus()} />
      </SolidFlow>
    </div>
  );
}
