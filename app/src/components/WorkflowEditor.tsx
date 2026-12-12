import { useProjectApi } from "../projectContext";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Background,
  Controls,
  ReactFlow,
  type Connection,
  type EdgeChange,
  type FitViewOptions,
  type NodeChange,
  type ReactFlowInstance,
} from "@xyflow/react";
import {
  type BotView,
  type DeliveryRoles,
  type NewWorkflow,
  type VerdictRule,
  type Workflow,
  type WorkflowDef,
  type WorkflowPos,
  type WorkflowStep,
} from "../api";
import { ROLES } from "../delivery";
import { errorMessage } from "../errors";
import {
  addStep,
  applyReview,
  arrowWord,
  arrowWords,
  botOf,
  companyProblems,
  connect,
  isApproval,
  LIMITS,
  movedTo,
  newStepId,
  removeArrow,
  removeStep,
  reportsVerdict,
  ROLE_CHOICE,
  rosterOf,
  setOutcome,
  setWho,
  tidy,
  toFlow,
  vendorName,
  withBot,
  withoutEmptyGates,
  workflowAdvice,
  workflowProblems,
} from "../workflows";
import {
  arrowEdge,
  edgeTypes,
  flowLabels,
  laidOut,
  nodeTypes,
  useNodeSizes,
  type ArrowEdge,
  type FlowNode,
} from "./WorkflowMap";

interface Props {
  workflow: Workflow | null;
  bots: BotView[];
  otherNames: string[];
  onSaved: (workflow: Workflow) => void;
  onCancel: () => void;
}

type Selected = { kind: "node" | "edge"; id: string } | null;

const START = "start";
const DONE = "done";
const STEP_W = 200;
const STEP_H = 64;
const END_W = 120;
const END_H = 48;
const GAP = 80;
const FIT: FitViewOptions<FlowNode> = { padding: 0.2, maxZoom: 1 };

const EMPTY: WorkflowDef = {
  version: 1,
  start: null,
  steps: [],
  start_pos: { x: (STEP_W - END_W) / 2, y: 0 },
  done_pos: { x: (STEP_W - END_W) / 2, y: END_H + GAP + STEP_H + GAP / 2 },
};

/** The proof a step's verdict gives of a defect, kept while its evidence boxes change: the editor has no box for it. */
function proof(step: WorkflowStep): Pick<VerdictRule, "proves"> {
  return step.verdict?.proves ? { proves: step.verdict.proves } : {};
}

function arrowAt(edgeId: string): { from: string; index: number } | null {
  const cut = edgeId.lastIndexOf(":");
  const from = edgeId.slice(0, cut);
  return from === START ? null : { from, index: Number(edgeId.slice(cut + 1)) };
}

function placeNew(def: WorkflowDef, anchorId: string | null): { pos: WorkflowPos; done: WorkflowPos | null } {
  const anchor =
    def.steps.find((s) => s.id === anchorId && s.pos) ?? [...def.steps].reverse().find((s) => s.pos !== null);
  const start = def.start_pos;
  const pos = anchor?.pos
    ? { x: anchor.pos.x, y: anchor.pos.y + STEP_H + GAP }
    : start
      ? { x: start.x - (STEP_W - END_W) / 2, y: start.y + END_H + GAP }
      : { x: 0, y: 0 };
  const boxes = def.steps.flatMap((s) => (s.pos ? [{ ...s.pos, w: STEP_W, h: STEP_H }] : []));
  if (start) boxes.push({ ...start, w: END_W, h: END_H });
  const covers = (b: { x: number; y: number; w: number; h: number }) =>
    pos.x < b.x + b.w && b.x < pos.x + STEP_W && pos.y < b.y + b.h && b.y < pos.y + STEP_H;
  while (boxes.some(covers)) pos.x += STEP_W + GAP / 2;
  const done = def.done_pos;
  if (done && covers({ ...done, w: END_W, h: END_H })) return { pos, done: { x: done.x, y: pos.y + STEP_H + GAP } };
  return { pos, done };
}

function cleaned(draft: NewWorkflow): NewWorkflow {
  return {
    name: draft.name.trim(),
    when_to_use: draft.when_to_use.trim(),
    def: {
      ...draft.def,
      steps: draft.def.steps.map((s) =>
        withoutEmptyGates({
          ...s,
          name: s.name.trim(),
          arrows: s.arrows.map((a) => ({ ...a, outcome: a.outcome?.trim() || null })),
        }),
      ),
    },
  };
}

function typing(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

export default function WorkflowEditor({ workflow, bots, otherNames, onSaved, onCancel }: Props) {
  const api = useProjectApi();
  const { t } = useTranslation();
  const [draft, setDraft] = useState<NewWorkflow>(() =>
    workflow
      ? { name: workflow.name, when_to_use: workflow.when_to_use, def: laidOut(workflow.def) }
      : { name: "", when_to_use: "", def: EMPTY },
  );
  const [selected, setSelected] = useState<Selected>(null);
  const selectedRef = useRef(selected);
  selectedRef.current = selected;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const flowRef = useRef<ReactFlowInstance<FlowNode, ArrowEdge> | null>(null);
  const [fitAgain, setFitAgain] = useState(0);
  const { note, measured } = useNodeSizes();
  const def = draft.def;
  const editDef = useCallback(
    (change: (def: WorkflowDef) => WorkflowDef) => setDraft((d) => ({ ...d, def: change(d.def) })),
    [],
  );

  // The bots the Delivery setup chose for each role, which role steps take. Until they are read, or if the read
  // fails, the roles have no bot: their steps show none, and the engine checks them when the workflow is saved.
  const [roles, setRoles] = useState<DeliveryRoles | null>(null);
  useEffect(() => {
    let live = true;
    api
      .getDeliverySettings()
      .then((view) => {
        if (live) setRoles(view.settings?.roles ?? null);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [api]);

  const botIds = useMemo(() => new Set(bots.map((b) => b.id)), [bots]);
  const roster = useMemo(() => rosterOf(bots), [bots]);
  // Problems the engine would refuse the workflow for keep Save off. Advice on the AI companies the bots use never
  // does: a team with bots of one AI company can work.
  const problems = useMemo(() => workflowProblems(draft, roster, otherNames), [draft, roster, otherNames]);
  const problemTexts = [...new Set(problems.map((p) => errorMessage(t, p)))];
  const advice = useMemo(() => workflowAdvice(def, roster, roles), [def, roster, roles]);
  const adviceTexts = [...new Set(advice.map((p) => errorMessage(t, p)))];

  const flow = useMemo(() => {
    const { nodes, edges } = toFlow(def, bots, problems, t, roles);
    const noStart = problems.some((p) => p.code === "workflowNoStart");
    const advised = new Set(advice.map((p) => p.stepId));
    const bad = new Set(
      problems.flatMap((p) =>
        p.stepId !== undefined && p.arrowIndex !== undefined ? [`${p.stepId}:${p.arrowIndex}`] : [],
      ),
    );
    return {
      nodes: nodes.map(
        (n): FlowNode => ({
          ...n,
          selected: selected?.kind === "node" && selected.id === n.id,
          deletable: n.type === "step",
          className:
            n.data.problem || (n.id === START && noStart)
              ? "wf-problem"
              : advised.has(n.id)
                ? "wf-advice"
                : undefined,
        }),
      ),
      edges: edges.map((e): ArrowEdge => {
        const at = arrowAt(e.id);
        const from = at && def.steps.find((s) => s.id === at.from);
        // Approval and verdict arrows take their word from the list in the side panel, not as free text.
        const free = from ? arrowWords(from) === null : false;
        return {
          ...arrowEdge(e, bad.has(e.id) ? "problem" : null),
          selected: selected?.kind === "edge" && selected.id === e.id,
          data: at
            ? {
                outcome: from?.arrows[at.index]?.outcome ?? "",
                onOutcome: free ? (text: string) => editDef((d) => setOutcome(d, at.from, at.index, text)) : undefined,
                onSelect: () => setSelected({ kind: "edge", id: e.id }),
              }
            : {},
        };
      }),
    };
  }, [def, bots, problems, advice, selected, editDef, t, roles]);
  const nodes = useMemo(() => measured(flow.nodes), [measured, flow.nodes]);
  const labels = useMemo(() => flowLabels(t), [t]);

  const select = useCallback((kind: "node" | "edge", changes: (NodeChange<FlowNode> | EdgeChange<ArrowEdge>)[]) => {
    for (const c of changes) {
      if (c.type !== "select") continue;
      if (c.selected) setSelected({ kind, id: c.id });
      else setSelected((current) => (current?.kind === kind && current.id === c.id ? null : current));
    }
  }, []);
  const onNodesChange = useCallback(
    (changes: NodeChange<FlowNode>[]) => {
      note(changes);
      const moves = changes.flatMap((c) =>
        c.type === "position" && c.position
          ? [{ id: c.id, pos: { x: Math.round(c.position.x), y: Math.round(c.position.y) } }]
          : [],
      );
      if (moves.length > 0) editDef((d) => moves.reduce((acc, m) => movedTo(acc, m.id, m.pos), d));
      select("node", changes);
    },
    [note, editDef, select],
  );
  const onEdgesChange = useCallback((changes: EdgeChange<ArrowEdge>[]) => select("edge", changes), [select]);

  function onConnect({ source, target }: Connection) {
    if (source === DONE || target === START) return;
    const next = connect(def, source, target);
    editDef(() => next);
    const arrows = next.steps.find((s) => s.id === source)?.arrows ?? [];
    if (arrows.length > 1) setSelected({ kind: "edge", id: `${source}:${arrows.findIndex((a) => a.to === target)}` });
  }

  const removeSelection = useCallback(() => {
    const current = selectedRef.current;
    if (!current || (current.kind === "node" && (current.id === START || current.id === DONE))) return false;
    if (current.kind === "node") editDef((d) => removeStep(d, current.id));
    else {
      const at = arrowAt(current.id);
      editDef((d) => (at ? removeArrow(d, at.from, at.index) : { ...d, start: null }));
    }
    setSelected(null);
    return true;
  }, [editDef]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.key === "Delete" || e.key === "Backspace") && !typing(e.target) && removeSelection()) e.preventDefault();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [removeSelection]);

  function addBox() {
    const id = newStepId(def);
    const { pos, done } = placeNew(def, selected?.kind === "node" ? selected.id : null);
    let next = addStep({ ...def, done_pos: done }, "", pos);
    if (next.start === null) next = connect(next, START, id);
    editDef(() => next);
    setSelected({ kind: "node", id });
    setFitAgain((n) => n + 1);
  }

  function tidyUp() {
    editDef(tidy);
    setFitAgain((n) => n + 1);
  }
  useEffect(() => {
    if (fitAgain > 0) void flowRef.current?.fitView(FIT);
  }, [fitAgain]);

  async function save() {
    if (problems.length > 0) return;
    setBusy(true);
    setError(null);
    try {
      const input = cleaned(draft);
      onSaved(workflow ? await api.updateWorkflow(workflow.id, input) : await api.createWorkflow(input));
    } catch (e) {
      setError(errorMessage(t, e));
      setBusy(false);
    }
  }

  const step = selected?.kind === "node" ? def.steps.find((s) => s.id === selected.id) : undefined;
  const editStep = (id: string, change: Partial<WorkflowStep>) =>
    editDef((d) => ({ ...d, steps: d.steps.map((s) => (s.id === id ? { ...s, ...change } : s)) }));
  const nodeName = (id: string) =>
    id === START
      ? t("workflowEditor.start")
      : id === DONE
        ? t("workflowEditor.done")
        : def.steps.find((s) => s.id === id)?.name.trim() || t("workflowEditor.unnamed");
  const arrow = selected?.kind === "edge" ? flow.edges.find((e) => e.id === selected.id) : undefined;
  const companyOf = (botId: string) => {
    const member = roster.get(botId);
    if (!member) return null;
    return member.vendor
      ? t("workflowEditor.companyOf", { company: vendorName(member.vendor) })
      : t("workflowEditor.companyUnknown");
  };
  const wordText = (s: WorkflowStep, word: string) => t(isApproval(s) ? `approval.${word}` : `verdict.${word}`);

  function stepPanel(step: WorkflowStep) {
    const approval = isApproval(step);
    const botSteps = def.steps.filter((s) => s.id !== step.id && !isApproval(s));
    // Steps a check names that are not bot steps stay listed, so the check can be undone.
    const listed = (ids: string[]) => [
      ...botSteps.map((s) => s.id),
      ...ids.filter((id) => !botSteps.some((s) => s.id === id)),
    ];
    const makers = listed(step.review ? [step.review.maker] : []);
    const ticked = step.independent_of ?? [];
    const others = listed(ticked);
    const rounds = Array.from({ length: LIMITS.reviewRounds }, (_, i) => i + 1);
    if (step.review && !rounds.includes(step.review.max_rounds)) rounds.push(step.review.max_rounds);
    const warnings = [...new Set(companyProblems(def, roster, step, roles).map((p) => errorMessage(t, p)))];
    const company = companyOf(botOf(step, roles));
    const roleBot = step.role ? roster.get(botOf(step, roles)) : undefined;
    return (
      <>
        <label>
          {t("workflowEditor.stepName")}
          <input value={step.name} onChange={(e) => editStep(step.id, { name: e.target.value })} />
        </label>
        <fieldset>
          <legend>{t("workflowEditor.who")}</legend>
          <label className="work-check">
            <input
              type="radio"
              name={`wf-who-${step.id}`}
              checked={!approval}
              onChange={() => editDef((d) => setWho(d, step.id, "bot"))}
            />
            {t("workflowEditor.whoBot")}
          </label>
          <label className="work-check">
            <input
              type="radio"
              name={`wf-who-${step.id}`}
              checked={approval}
              onChange={() => editDef((d) => setWho(d, step.id, "approval"))}
            />
            {t("workflowEditor.whoApproval")}
          </label>
          {approval && <p className="muted wf-hint">{t("workflowEditor.approvalHint")}</p>}
        </fieldset>
        {!approval && (
          <>
            <label>
              {t("workflowEditor.bot")}
              <select
                value={step.role ? `${ROLE_CHOICE}${step.role}` : step.bot_id}
                onChange={(e) =>
                  editDef((d) => ({
                    ...d,
                    steps: d.steps.map((s) => (s.id === step.id ? withBot(s, e.target.value) : s)),
                  }))
                }
              >
                {!step.role && !botIds.has(step.bot_id) && (
                  <option value={step.bot_id}>{t("workflowEditor.noBot")}</option>
                )}
                {bots.map((b) => (
                  <option key={b.id} value={b.id}>
                    {b.display_name} (@{b.handle})
                  </option>
                ))}
                <optgroup label={t("workflowEditor.roles")}>
                  {ROLES.map((role) => (
                    <option key={role} value={`${ROLE_CHOICE}${role}`}>
                      {t(`workflowEditor.role_${role}`)}
                    </option>
                  ))}
                </optgroup>
              </select>
              {step.role && (
                <span className="muted">
                  {roleBot ? t("workflowEditor.roleNow", { bot: roleBot.handle }) : t("workflowEditor.roleUnset")}
                </span>
              )}
              {company && <span className="muted">{company}</span>}
            </label>
            <fieldset>
              <legend>{t("workflowEditor.checks")}</legend>
              <label className="work-check">
                <input
                  type="checkbox"
                  checked={step.automatic_child_review ?? false}
                  disabled={!!step.plan_review}
                  onChange={(e) => editStep(step.id, { automatic_child_review: e.target.checked })}
                />
                {t("work.automaticReview")}
              </label>
              <label className="work-check">
                <input
                  type="checkbox"
                  checked={reportsVerdict(step)}
                  disabled={step.review != null}
                  onChange={(e) => editStep(step.id, { verdict: e.target.checked ? { evidence: "none" } : null })}
                />
                {t("workflowEditor.reportsVerdict")}
              </label>
              {reportsVerdict(step) && (
                <label className="work-check wf-nested">
                  <input
                    type="checkbox"
                    checked={step.verdict?.evidence === "receipt"}
                    onChange={(e) =>
                      editStep(step.id, { verdict: { evidence: e.target.checked ? "receipt" : "none", ...proof(step) } })
                    }
                  />
                  {t("workflowEditor.requiresEvidence")}
                </label>
              )}
              {step.verdict?.evidence === "receipt" && (
                <label className="work-check wf-nested">
                  <input
                    type="checkbox"
                    checked={step.verdict.covers_approved ?? false}
                    onChange={(e) =>
                      editStep(step.id, {
                        verdict: e.target.checked
                          ? { evidence: "receipt", covers_approved: true, ...proof(step) }
                          : { evidence: "receipt", ...proof(step) },
                      })
                    }
                  />
                  {t("workflowEditor.coversApproved")}
                </label>
              )}
              <label>
                {t("workflowEditor.reviews")}
                <select
                  value={step.review?.maker ?? ""}
                  onChange={(e) => editDef((d) => applyReview(d, step.id, e.target.value || null))}
                >
                  <option value="">{t("workflowEditor.reviewsNone")}</option>
                  {makers.map((id) => (
                    <option key={id} value={id}>
                      {nodeName(id)}
                    </option>
                  ))}
                </select>
              </label>
              {step.review && (
                <label className="wf-nested">
                  {t("workflowEditor.maxRounds")}
                  <select
                    value={String(step.review.max_rounds)}
                    onChange={(e) =>
                      editStep(step.id, { review: { ...step.review!, max_rounds: Number(e.target.value) } })
                    }
                  >
                    {rounds.map((n) => (
                      <option key={n} value={String(n)}>
                        {n}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {step.review && (
                <label className="work-check wf-nested">
                  <input
                    type="checkbox"
                    checked={step.review.lessons ?? false}
                    onChange={(e) => {
                      // Off is saved without the field, as a loop without lessons was saved before.
                      const { lessons: _, ...loop } = step.review!;
                      editStep(step.id, { review: e.target.checked ? { ...loop, lessons: true } : loop });
                    }}
                  />
                  {t("workflowEditor.keepsLessons")}
                </label>
              )}
              {others.length > 0 && (
                <fieldset>
                  <legend>{t("workflowEditor.independentOf")}</legend>
                  {others.map((id) => {
                    const other = def.steps.find((s) => s.id === id);
                    const otherCompany = companyOf(other ? botOf(other, roles) : "");
                    return (
                      <label key={id} className="work-check">
                        <input
                          type="checkbox"
                          checked={ticked.includes(id)}
                          onChange={(e) =>
                            editStep(step.id, {
                              independent_of: e.target.checked ? [...ticked, id] : ticked.filter((x) => x !== id),
                            })
                          }
                        />
                        <span className="wf-check-text">
                          {nodeName(id)}
                          {otherCompany && <span className="muted">{otherCompany}</span>}
                        </span>
                      </label>
                    );
                  })}
                </fieldset>
              )}
              {warnings.map((text) => (
                <p key={text} className="warning-text" role="status">
                  {text}
                </p>
              ))}
            </fieldset>
          </>
        )}
        <label className="wf-instructions">
          {t(approval ? "workflowEditor.whatToCheck" : "workflowEditor.instructions")}
          <textarea
            value={step.instructions}
            onChange={(e) => editStep(step.id, { instructions: e.target.value })}
            rows={approval ? 6 : 12}
          />
          <span className="muted">
            {t(approval ? "workflowEditor.whatToCheckHint" : "workflowEditor.instructionsHint")}
          </span>
        </label>
        <div className="actions start">
          <button className="danger" onClick={removeSelection}>
            {t("workflowEditor.deleteStep")}
          </button>
        </div>
      </>
    );
  }

  function arrowPanel(edge: ArrowEdge) {
    const at = arrowAt(edge.id);
    const from = at ? def.steps.find((s) => s.id === at.from) : undefined;
    const outcome = from && at ? from.arrows[at.index] : undefined;
    const words = from ? arrowWords(from) : null;
    const hint =
      edge.source === START
        ? "workflowEditor.startArrowHint"
        : !from || !words
          ? "workflowEditor.arrowHint"
          : isApproval(from)
            ? "workflowEditor.arrowApprovalHint"
            : "workflowEditor.arrowVerdictHint";
    const current = from && outcome ? (arrowWord(from, outcome) ?? outcome.outcome?.trim() ?? "") : "";
    return (
      <>
        <h2>{t("workflowEditor.arrowTitle", { from: nodeName(edge.source), to: nodeName(edge.target) })}</h2>
        {from && at && words && (
          <label>
            {t("workflowEditor.arrowFor")}
            <select value={current} onChange={(e) => editDef((d) => setOutcome(d, at.from, at.index, e.target.value))}>
              {!words.includes(current) && <option value={current}>{current || t("workflowEditor.arrowNone")}</option>}
              {words.map((w) => (
                <option key={w} value={w}>
                  {wordText(from, w)}
                </option>
              ))}
            </select>
          </label>
        )}
        <p className="muted">{t(hint)}</p>
        <div className="actions start">
          <button className="danger" onClick={removeSelection}>
            {t("workflowEditor.deleteArrow")}
          </button>
        </div>
      </>
    );
  }

  return (
    <div className="wf-editor">
      <div className="wf-head">
        <h1>{workflow ? t("workflowEditor.editTitle", { name: workflow.name }) : t("workflowEditor.createTitle")}</h1>
        <div className="wf-fields">
          <label>
            {t("workflowEditor.name")}
            <input
              value={draft.name}
              onChange={(e) => setDraft((d) => ({ ...d, name: e.target.value }))}
              placeholder={t("workflowEditor.namePlaceholder")}
              autoFocus={!workflow}
            />
          </label>
          <label className="wf-when">
            {t("workflowEditor.when")}
            <input
              value={draft.when_to_use}
              onChange={(e) => setDraft((d) => ({ ...d, when_to_use: e.target.value }))}
              placeholder={t("workflowEditor.whenPlaceholder")}
            />
            <span className="muted">{t("workflowEditor.whenHint")}</span>
          </label>
        </div>
        <div className="wf-toolbar">
          <button onClick={addBox} disabled={def.steps.length >= LIMITS.steps}>
            {t("workflowEditor.addStep")}
          </button>
          <button onClick={tidyUp}>{t("workflowEditor.tidy")}</button>
          <span className="wf-spacer" />
          <button onClick={onCancel}>{t("workflowEditor.cancel")}</button>
          <button className="primary" disabled={busy || problems.length > 0} onClick={() => void save()}>
            {busy ? t("workflowEditor.saving") : t("workflowEditor.save")}
          </button>
        </div>
        {(problemTexts.length > 0 || adviceTexts.length > 0 || error) && (
          <ul className="wf-problems">
            {error && (
              <li className="error-text" role="alert">
                {error}
              </li>
            )}
            {problemTexts.map((text) => (
              <li key={text} className="error-text">
                {text}
              </li>
            ))}
            {adviceTexts.map((text) => (
              <li key={`advice:${text}`} className="warning-text">
                {text}
              </li>
            ))}
          </ul>
        )}
      </div>
      <div className="wf-body">
        <div className="wf-flow wf-canvas">
          <ReactFlow
            nodes={nodes}
            edges={flow.edges}
            nodeTypes={nodeTypes}
            edgeTypes={edgeTypes}
            onNodesChange={onNodesChange}
            onEdgesChange={onEdgesChange}
            onConnect={onConnect}
            onPaneClick={() => setSelected(null)}
            onInit={(instance) => (flowRef.current = instance)}
            deleteKeyCode={null}
            selectionKeyCode={null}
            multiSelectionKeyCode={null}
            panOnScroll
            zoomOnDoubleClick={false}
            fitView
            fitViewOptions={FIT}
            ariaLabelConfig={labels}
          >
            <Background gap={16} />
            <Controls showInteractive={false} />
          </ReactFlow>
        </div>
        <aside className="wf-panel">
          {step ? (
            stepPanel(step)
          ) : arrow ? (
            arrowPanel(arrow)
          ) : (
            <p className="muted">{t("workflowEditor.panelHint")}</p>
          )}
        </aside>
      </div>
    </div>
  );
}
