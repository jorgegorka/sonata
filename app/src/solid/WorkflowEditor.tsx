import { createSignal, createMemo } from "solid-js";
import { t } from "./i18n";
import { useProjectApi } from "./context";

import { Background, Controls, SolidFlow, useSolidFlow, type FitViewOptions } from "@dschz/solid-flow";
import { untrack, createEffect, onSettled, onCleanup } from "solid-js";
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
  canvasRows,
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

export default function WorkflowEditor(props: Props) {
  const api = useProjectApi();

  const [draft, setDraft] = createSignal<NewWorkflow>(() =>
    props.workflow
      ? { name: props.workflow.name, when_to_use: props.workflow.when_to_use, def: laidOut(props.workflow.def) }
      : { name: "", when_to_use: "", def: EMPTY },
  );
  const [selected, setSelected] = createSignal<Selected>(null);
  let alive = true;
  onCleanup(() => {
    alive = false;
  });
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const [fitAgain, setFitAgain] = createSignal(0);

  const def = () => draft().def;
  const editDef = (change: (def: WorkflowDef) => WorkflowDef) => setDraft((d) => ({ ...d, def: change(d.def) }));
  // The bots the Delivery setup chose for each role, which role steps take. Until they are read, or if the read
  // fails, the roles have no bot: their steps show none, and the engine checks them when the workflow is saved.
  const [roles, setRoles] = createSignal<DeliveryRoles | null>(null);
  onSettled(() => {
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
  });

  const botIds = createMemo(() => new Set(props.bots.map((b) => b.id)));
  const roster = createMemo(() => rosterOf(props.bots));
  // Problems the engine would refuse the workflow for keep Save off. Advice on the AI companies the bots use never
  // does: a team with bots of one AI company can work.
  const problems = createMemo(() => workflowProblems(draft(), roster(), props.otherNames));
  const problemTexts = () => [...new Set(problems().map((p) => errorMessage(t, p)))];
  const advice = createMemo(() => workflowAdvice(def(), roster(), roles()));
  const adviceTexts = () => [...new Set(advice().map((p) => errorMessage(t, p)))];

  const flow = createMemo(() => {
    const { nodes, edges } = toFlow(def(), props.bots, problems(), t, roles());
    const noStart = problems().some((p) => p.code === "workflowNoStart");
    const advised = new Set(advice().map((p) => p.stepId));
    const bad = new Set(
      problems().flatMap((p) =>
        p.stepId !== undefined && p.arrowIndex !== undefined ? [`${p.stepId}:${p.arrowIndex}`] : [],
      ),
    );
    return {
      nodes: nodes.map((n): FlowNode => ({
        ...n,
        selected: selected()?.kind === "node" && selected()!.id === n.id,
        deletable: n.type === "step",
        class:
          n.data.problem || (n.id === START && noStart) ? "wf-problem" : advised.has(n.id) ? "wf-advice" : undefined,
      })),
      edges: edges.map((e): ArrowEdge => {
        const at = arrowAt(e.id);
        const from = at && def().steps.find((s) => s.id === at.from);
        // Approval and verdict arrows take their word from the list in the side panel, not as free text.
        const free = from ? arrowWords(from) === null : false;
        return {
          ...arrowEdge(e, bad.has(e.id) ? "problem" : null),
          selected: selected()?.kind === "edge" && selected()!.id === e.id,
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
  });
  const nodes = canvasRows(() => flow().nodes);
  const edges = canvasRows(() => flow().edges);
  function Fit() {
    const { flow: viewport, commands } = useSolidFlow();
    createEffect(
      () => viewport.nodesInitialized && fitAgain(),
      (value) => {
        if (!value) return;
        const frame = requestAnimationFrame(() => void commands.fitView(FIT));
        return () => cancelAnimationFrame(frame);
      },
    );
    return null;
  }

  function onConnect({ source, target }: { source: string; target: string }) {
    if (source === DONE || target === START) return;
    const next = connect(def(), source, target);
    editDef(() => next);
    const arrows = next.steps.find((s) => s.id === source)?.arrows ?? [];
    if (arrows.length > 1) setSelected({ kind: "edge", id: `${source}:${arrows.findIndex((a) => a.to === target)}` });
  }

  const removeSelection = () => {
    const current = selected();
    if (!current || (current.kind === "node" && (current.id === START || current.id === DONE))) return false;
    if (current.kind === "node") editDef((d) => removeStep(d, current.id));
    else {
      const at = arrowAt(current.id);
      editDef((d) => (at ? removeArrow(d, at.from, at.index) : { ...d, start: null }));
    }
    setSelected(null);
    return true;
  };
  onSettled(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.key === "Delete" || e.key === "Backspace") && !typing(e.target) && removeSelection()) e.preventDefault();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  });

  function addBox() {
    const id = newStepId(def());
    const { pos, done } = placeNew(def(), selected()?.kind === "node" ? selected()!.id : null);
    let next = addStep({ ...def(), done_pos: done }, "", pos);
    if (next.start === null) next = connect(next, START, id);
    editDef(() => next);
    setSelected({ kind: "node", id });
    setFitAgain((n) => n + 1);
  }

  function tidyUp() {
    editDef(tidy);
    setFitAgain((n) => n + 1);
  }
  async function save() {
    if (!alive || busy() || problems().length > 0) return;
    setBusy(true);
    setError(null);
    try {
      const input = cleaned(draft());
      const saved = props.workflow
        ? await api.updateWorkflow(props.workflow.id, input)
        : await api.createWorkflow(input);
      if (alive) props.onSaved(saved);
    } catch (e) {
      setError(errorMessage(t, e));
      setBusy(false);
    }
  }

  const step = () => (selected()?.kind === "node" ? def().steps.find((s) => s.id === selected()!.id) : undefined);
  const editStep = (id: string, change: Partial<WorkflowStep>) =>
    editDef((d) => ({ ...d, steps: d.steps.map((s) => (s.id === id ? { ...s, ...change } : s)) }));
  const nodeName = (id: string) =>
    id === START
      ? t("workflowEditor.start")
      : id === DONE
        ? t("workflowEditor.done")
        : def()
            .steps.find((s) => s.id === id)
            ?.name.trim() || t("workflowEditor.unnamed");
  const arrow = () => (selected()?.kind === "edge" ? flow().edges.find((e) => e.id === selected()!.id) : undefined);
  const companyOf = (botId: string) => {
    const member = roster().get(botId);
    if (!member) return null;
    return member.vendor
      ? t("workflowEditor.companyOf", { company: vendorName(member.vendor) })
      : t("workflowEditor.companyUnknown");
  };
  const wordText = (s: WorkflowStep, word: string) => t(isApproval(s) ? `approval.${word}` : `verdict.${word}`);

  // Text edits update the two fields in place. Rebuild the surrounding controls
  // only when the roster, review rules or available choices change.
  const panelStep = createMemo(
    () => {
      const current = step();
      if (!current) return;
      const { name, instructions, ...rules } = current;
      return rules;
    },
    {
      equals: (a, b) =>
        a === b ||
        (!!a &&
          !!b &&
          Object.keys({ ...a, ...b }).every((key) => a[key as keyof typeof a] === b[key as keyof typeof b])),
    },
  );
  const otherSteps = createMemo(() => def().steps.filter((other) => other.id !== step()?.id), {
    equals: (before, after) => before.length === after.length && before.every((row, index) => row === after[index]),
  });
  function stepPanel(rules: Omit<WorkflowStep, "name" | "instructions">) {
    const step: WorkflowStep = {
      ...rules,
      get name() {
        return activeText()?.name ?? "";
      },
      get instructions() {
        return activeText()?.instructions ?? "";
      },
    };
    function activeText() {
      return def().steps.find((s) => s.id === rules.id);
    }

    const approval = isApproval(step);
    const botSteps = otherSteps().filter((s) => !isApproval(s));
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
    const warnings = [
      ...new Set(companyProblems(untrack(def), roster(), step, roles()).map((p) => errorMessage(t, p))),
    ];
    const company = companyOf(botOf(step, roles()));
    const roleBot = step.role ? roster().get(botOf(step, roles())) : undefined;
    return (
      <>
        <label>
          {t("workflowEditor.stepName")}
          <input value={step.name} onInput={(e) => editStep(step.id, { name: e.currentTarget.value })} />
        </label>
        <fieldset>
          <legend>{t("workflowEditor.who")}</legend>
          <label class="work-check">
            <input
              type="radio"
              name={`wf-who-${step.id}`}
              checked={!approval}
              onChange={() => editDef((d) => setWho(d, step.id, "bot"))}
            />

            {t("workflowEditor.whoBot")}
          </label>
          <label class="work-check">
            <input
              type="radio"
              name={`wf-who-${step.id}`}
              checked={approval}
              onChange={() => editDef((d) => setWho(d, step.id, "approval"))}
            />

            {t("workflowEditor.whoApproval")}
          </label>
          {approval && <p class="muted wf-hint">{t("workflowEditor.approvalHint")}</p>}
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
                    steps: d.steps.map((s) => (s.id === step.id ? withBot(s, e.currentTarget.value) : s)),
                  }))
                }
              >
                {!step.role && !botIds().has(step.bot_id) && (
                  <option value={step.bot_id}>{t("workflowEditor.noBot")}</option>
                )}
                {props.bots.map((b) => (
                  <option value={b.id}>
                    {b.display_name} (@{b.handle})
                  </option>
                ))}
                <optgroup label={t("workflowEditor.roles")}>
                  {ROLES.map((role) => (
                    <option value={`${ROLE_CHOICE}${role}`}>{t(`workflowEditor.role_${role}`)}</option>
                  ))}
                </optgroup>
              </select>
              {step.role && (
                <span class="muted">
                  {roleBot ? t("workflowEditor.roleNow", { bot: roleBot.handle }) : t("workflowEditor.roleUnset")}
                </span>
              )}
              {company && <span class="muted">{company}</span>}
            </label>
            <fieldset>
              <legend>{t("workflowEditor.checks")}</legend>
              <label class="work-check">
                <input
                  type="checkbox"
                  checked={step.automatic_child_review ?? false}
                  disabled={!!step.plan_review}
                  onChange={(e) => editStep(step.id, { automatic_child_review: e.currentTarget.checked })}
                />

                {t("work.automaticReview")}
              </label>
              <label class="work-check">
                <input
                  type="checkbox"
                  checked={reportsVerdict(step)}
                  disabled={step.review != null}
                  onChange={(e) =>
                    editStep(step.id, { verdict: e.currentTarget.checked ? { evidence: "none" } : null })
                  }
                />

                {t("workflowEditor.reportsVerdict")}
              </label>
              {reportsVerdict(step) && (
                <label class="work-check wf-nested">
                  <input
                    type="checkbox"
                    checked={step.verdict?.evidence === "receipt"}
                    onChange={(e) =>
                      editStep(step.id, {
                        verdict: { evidence: e.currentTarget.checked ? "receipt" : "none", ...proof(step) },
                      })
                    }
                  />

                  {t("workflowEditor.requiresEvidence")}
                </label>
              )}
              {step.verdict?.evidence === "receipt" && (
                <label class="work-check wf-nested">
                  <input
                    type="checkbox"
                    checked={step.verdict.covers_approved ?? false}
                    onChange={(e) =>
                      editStep(step.id, {
                        verdict: e.currentTarget.checked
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
                  onChange={(e) => editDef((d) => applyReview(d, step.id, e.currentTarget.value || null))}
                >
                  <option value="">{t("workflowEditor.reviewsNone")}</option>
                  {makers.map((id) => (
                    <option value={id}>{nodeName(id)}</option>
                  ))}
                </select>
              </label>
              {step.review && (
                <label class="wf-nested">
                  {t("workflowEditor.maxRounds")}
                  <select
                    value={String(step.review.max_rounds)}
                    onChange={(e) =>
                      editStep(step.id, { review: { ...step.review!, max_rounds: Number(e.currentTarget.value) } })
                    }
                  >
                    {rounds.map((n) => (
                      <option value={String(n)}>{n}</option>
                    ))}
                  </select>
                </label>
              )}
              {step.review && (
                <label class="work-check wf-nested">
                  <input
                    type="checkbox"
                    checked={step.review.lessons ?? false}
                    onChange={(e) => {
                      // Off is saved without the field, as a loop without lessons was saved before.
                      const { lessons: _, ...loop } = step.review!;
                      editStep(step.id, { review: e.currentTarget.checked ? { ...loop, lessons: true } : loop });
                    }}
                  />

                  {t("workflowEditor.keepsLessons")}
                </label>
              )}
              {others.length > 0 && (
                <fieldset>
                  <legend>{t("workflowEditor.independentOf")}</legend>
                  {others.map((id) => {
                    const other = def().steps.find((s) => s.id === id);
                    const otherCompany = companyOf(other ? botOf(other, roles()) : "");
                    return (
                      <label class="work-check">
                        <input
                          type="checkbox"
                          checked={ticked.includes(id)}
                          onChange={(e) =>
                            editStep(step.id, {
                              independent_of: e.currentTarget.checked
                                ? [...ticked, id]
                                : ticked.filter((x) => x !== id),
                            })
                          }
                        />

                        <span class="wf-check-text">
                          {nodeName(id)}
                          {otherCompany && <span class="muted">{otherCompany}</span>}
                        </span>
                      </label>
                    );
                  })}
                </fieldset>
              )}
              {warnings.map((text) => (
                <p class="warning-text" role="status">
                  {text}
                </p>
              ))}
            </fieldset>
          </>
        )}
        <label class="wf-instructions">
          {t(approval ? "workflowEditor.whatToCheck" : "workflowEditor.instructions")}
          <textarea
            value={step.instructions}
            onInput={(e) => editStep(step.id, { instructions: e.currentTarget.value })}
            rows={approval ? 6 : 12}
          />

          <span class="muted">
            {t(approval ? "workflowEditor.whatToCheckHint" : "workflowEditor.instructionsHint")}
          </span>
        </label>
        <div class="actions start">
          <button class="danger" onClick={removeSelection}>
            {t("workflowEditor.deleteStep")}
          </button>
        </div>
      </>
    );
  }

  function arrowPanel(edge: ArrowEdge) {
    const at = arrowAt(edge.id);
    const from = at ? def().steps.find((s) => s.id === at.from) : undefined;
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
            <select
              value={current}
              onChange={(e) => editDef((d) => setOutcome(d, at.from, at.index, e.currentTarget.value))}
            >
              {!words.includes(current) && <option value={current}>{current || t("workflowEditor.arrowNone")}</option>}
              {words.map((w) => (
                <option value={w}>{wordText(from, w)}</option>
              ))}
            </select>
          </label>
        )}
        <p class="muted">{t(hint)}</p>
        <div class="actions start">
          <button class="danger" onClick={removeSelection}>
            {t("workflowEditor.deleteArrow")}
          </button>
        </div>
      </>
    );
  }

  return (
    <div class="wf-editor">
      <div class="wf-head">
        <h1>
          {props.workflow
            ? t("workflowEditor.editTitle", { name: props.workflow.name })
            : t("workflowEditor.createTitle")}
        </h1>
        <div class="wf-fields">
          <label>
            {t("workflowEditor.name")}
            <input
              value={draft().name}
              onInput={(e) => setDraft((d) => ({ ...d, name: e.currentTarget.value }))}
              placeholder={t("workflowEditor.namePlaceholder")}
              autofocus={!props.workflow}
            />
          </label>
          <label class="wf-when">
            {t("workflowEditor.when")}
            <input
              value={draft().when_to_use}
              onInput={(e) => setDraft((d) => ({ ...d, when_to_use: e.currentTarget.value }))}
              placeholder={t("workflowEditor.whenPlaceholder")}
            />

            <span class="muted">{t("workflowEditor.whenHint")}</span>
          </label>
        </div>
        <div class="wf-toolbar">
          <button onClick={addBox} disabled={def().steps.length >= LIMITS.steps}>
            {t("workflowEditor.addStep")}
          </button>
          <button onClick={tidyUp}>{t("workflowEditor.tidy")}</button>
          <span class="wf-spacer" />
          <button onClick={props.onCancel}>{t("workflowEditor.cancel")}</button>
          <button class="primary" disabled={busy() || problems().length > 0} onClick={() => void save()}>
            {busy() ? t("workflowEditor.saving") : t("workflowEditor.save")}
          </button>
        </div>
        {(problemTexts().length > 0 || adviceTexts().length > 0 || error()) && (
          <ul class="wf-problems">
            {error() && (
              <li class="error-text" role="alert">
                {error()}
              </li>
            )}
            {problemTexts().map((text) => (
              <li class="error-text">{text}</li>
            ))}
            {adviceTexts().map((text) => (
              <li class="warning-text">{text}</li>
            ))}
          </ul>
        )}
      </div>
      <div class="wf-body">
        <div class="wf-flow wf-canvas">
          <SolidFlow
            nodes={nodes}
            edges={edges}
            nodeTypes={nodeTypes}
            edgeTypes={edgeTypes}
            onSelectionChange={({ nodes, edges }) => {
              const next: Selected = nodes[0]
                ? { kind: "node", id: nodes[0].id }
                : edges[0]
                  ? { kind: "edge", id: edges[0].id }
                  : null;
              if (next?.kind !== selected()?.kind || next?.id !== selected()?.id) setSelected(next);
            }}
            onNodesChange={(changes) => {
              const moves = nodes.flatMap((node) =>
                changes
                  .getForNode(node.id)
                  .flatMap((change) =>
                    change.type === "position" && change.position
                      ? [{ id: node.id, pos: { x: Math.round(change.position.x), y: Math.round(change.position.y) } }]
                      : [],
                  ),
              );
              if (moves.length) editDef((d) => moves.reduce((acc, m) => movedTo(acc, m.id, m.pos), d));
            }}
            onConnect={onConnect}
            onPaneClick={() => setSelected(null)}
            deleteKey={null}
            selectionKey={null}
            multiSelectionKey={null}
            panOnScroll
            zoomOnDoubleClick={false}
            fitView
            fitViewOptions={FIT}
            ariaLabelConfig={flowLabels(t)}
          >
            <Fit />
            <Background gap={16} />
            <Controls showLock={false} />
          </SolidFlow>
        </div>
        <aside class="wf-panel">
          {panelStep() ? (
            stepPanel(panelStep()!)
          ) : arrow() ? (
            arrowPanel(arrow()!)
          ) : (
            <p class="muted">{t("workflowEditor.panelHint")}</p>
          )}
        </aside>
      </div>
    </div>
  );
}
