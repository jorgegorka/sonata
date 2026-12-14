import dagre from "@dagrejs/dagre";
/** Serializable diagram projection. Measurements, gestures and selection belong to the canvas. */
export interface GraphNode<Data> {
  id: string;
  type: string;
  position: WorkflowPos;
  data: Data;
}
export interface GraphEdge {
  id: string;
  source: string;
  target: string;
  label?: string;
}
import type {
  BotView,
  DeliveryRoles,
  DeliverySettings,
  NewWorkflow,
  Provider,
  RunGlance,
  Verdict,
  Visit,
  Workflow,
  WorkflowArrow,
  WorkflowDef,
  WorkflowPos,
  WorkflowStep,
} from "./api";
import type { BotDraft } from "./botForm";
import { draftOf, roleProblems, type Role } from "./delivery";
import type { Translate } from "./state";

export const LIMITS = {
  name: 40,
  when: 300,
  steps: 30,
  stepName: 40,
  arrows: 6,
  outcome: 60,
  reviewRounds: 5,
};

const FORMAT = 2;
const START = "start";
const DONE = "done";
const REVIEW_ROUNDS_DEFAULT = 3;

const VERDICTS = ["passed", "changes_needed", "blocked", "failed"] as const;
const APPROVAL_WORDS = ["approved", "changes_requested"] as const;
const [PASSED, CHANGES_NEEDED] = VERDICTS;
const [APPROVED, CHANGES_REQUESTED] = APPROVAL_WORDS;

/** The AI companies Sonata recognizes, with the names the user sees
 * (`gates.rs` COMPANIES). */
const COMPANIES: [string, string][] = [
  ["anthropic", "Anthropic"],
  ["openai", "OpenAI"],
  ["xai", "xAI"],
  ["google", "Google"],
];

/** Model name prefixes that give their company away
 * (`gates.rs` MODEL_PREFIXES). */
const MODEL_PREFIXES: [string, string][] = [
  ["claude", "anthropic"],
  ["gpt", "openai"],
  ["o1", "openai"],
  ["o3", "openai"],
  ["o4", "openai"],
  ["grok", "xai"],
  ["gemini", "google"],
];

const asciiLower = (s: string) => s.replace(/[A-Z]/g, (c) => c.toLowerCase());

/** The AI company behind a bot, or null when Sonata can't tell: the port of
 * `gates::vendor`. Claude, Codex, Grok and Antigravity bots run their maker's
 * models. Cursor and OpenCode bots are told by their model: `company/model`,
 * `gateway/company/model`, or a model name such as `gpt-5`. */
export function vendorOf(
  provider: Provider,
  model: string | null,
): string | null {
  if (provider === "claude") return "anthropic";
  if (provider === "codex") return "openai";
  if (provider === "grok") return "xai";
  if (provider === "antigravity") return "google";
  if (model === null) return null;
  const m = asciiLower(model.trim());
  const cut = m.lastIndexOf("/");
  const path = cut < 0 ? "" : m.slice(0, cut);
  const name = cut < 0 ? m : m.slice(cut + 1);
  for (const part of path.split("/")) {
    const id = part === "x-ai" ? "xai" : part;
    if (COMPANIES.some(([c]) => c === id)) return id;
  }
  const prefix = MODEL_PREFIXES.find(([p]) => name.startsWith(p));
  return prefix?.[1] ?? null;
}

/** The name the user sees for a company `vendorOf` returned. */
export function vendorName(vendor: string): string {
  return COMPANIES.find(([id]) => id === vendor)?.[1] ?? vendor;
}

/** The bots a definition may use, keyed by the id its steps hold
 * (`gates::Roster`). */
export type Roster = Map<string, { handle: string; vendor: string | null }>;

export function rosterOf(
  bots: Pick<BotView, "id" | "handle" | "provider" | "model">[],
): Roster {
  return new Map(
    bots.map((b) => [
      b.id,
      { handle: b.handle, vendor: vendorOf(b.provider, b.model) },
    ]),
  );
}

export const isApproval = (s: WorkflowStep) => s.kind === "approval";

/** The value the bot select of a step gives a Delivery role: `role:writer`. */
export const ROLE_CHOICE = "role:";

/** The id of the bot that does step `s`: its own, or for a step that takes its bot from a Delivery role, the bot
 * `roles` chose for that role; "" while it has none. */
export function botOf(s: WorkflowStep, roles: DeliveryRoles | null): string {
  if (!s.role || s.bot_id !== "") return s.bot_id;
  return roles?.[s.role] ?? "";
}

/** A step of `def` takes its bot from a Delivery role. */
export const usesRoles = (def: WorkflowDef) => def.steps.some((s) => s.role != null);
/** Whether a task that runs `def` may ask for no review: one of its review loops is scaled. */
export const scalesReview = (def: WorkflowDef) => def.steps.some((s) => s.review?.scaled === true);
/** A step of `def` proves a defect with a test, which Sonata checks in the task's own copy of the code. */
export const provesDefect = (def: WorkflowDef) => def.steps.some((s) => s.verdict?.proves != null);

/** Step `s` done by what the bot select chose: a bot id, or `role:<role>` for the bot the Delivery setup chose for
 * that role. */
export function withBot(s: WorkflowStep, choice: string): WorkflowStep {
  const { role: _, ...rest } = s;
  if (!choice.startsWith(ROLE_CHOICE)) return { ...rest, bot_id: choice };
  return { ...rest, bot_id: "", role: choice.slice(ROLE_CHOICE.length) as Role };
}

/** A step reports a verdict when it says so or reviews another step. */
export const reportsVerdict = (s: WorkflowStep) =>
  s.verdict != null || s.review != null;

/** The only words the arrows of `s` may carry, or null for free text. */
export function arrowWords(s: WorkflowStep): readonly string[] | null {
  if (isApproval(s)) return APPROVAL_WORDS;
  return reportsVerdict(s) ? VERDICTS : null;
}

const label = (a: WorkflowArrow) => (a.outcome ?? "").trim();
const labeled = (a: WorkflowArrow, word: string) =>
  asciiLower(label(a)) === word;

/** The allowed word an arrow of `s` carries, matched like the engine does. */
export function arrowWord(
  s: WorkflowStep,
  a: WorkflowArrow,
): string | undefined {
  return arrowWords(s)?.find((w) => labeled(a, w));
}

/** The index of the arrow a verdict step takes on `verdict`, or -1: no
 * arrow, which for Passed out of a step without arrows means Done. */
function verdictArrow(s: WorkflowStep, verdict: string): number {
  const i = s.arrows.findIndex((a) => labeled(a, verdict));
  if (i >= 0 || verdict !== PASSED) return i;
  return s.arrows.length === 1 && label(s.arrows[0]) === "" ? 0 : -1;
}

/** Where a verdict step goes on `verdict` (`gates::follow_verdict`); null:
 * the run stops for the user. */
function followVerdict(s: WorkflowStep, verdict: string): string | null {
  const i = verdictArrow(s, verdict);
  if (i >= 0) return s.arrows[i].to;
  return verdict === PASSED && s.arrows.length === 0 ? DONE : null;
}

/** The bot step `id` names, unless it is `s` itself. */
function otherBotStep(
  def: WorkflowDef,
  s: WorkflowStep,
  id: string,
): WorkflowStep | undefined {
  return def.steps.find((o) => o.id === id && o.id !== s.id && !isApproval(o));
}

/** Drops the fields that stand for no gate, so a step without gates keeps
 * the shape it had before gates. */
export function withoutEmptyGates(s: WorkflowStep): WorkflowStep {
  const out = { ...s };
  if (out.kind !== "approval") delete out.kind;
  if (out.verdict == null) delete out.verdict;
  if (out.review == null) delete out.review;
  if (!out.independent_of?.length) delete out.independent_of;
  return out;
}

const STEP_W = 200;
const STEP_H = 64;
const END_W = 120;
const END_H = 48;
const RANKSEP = 80;
const NODESEP = 60;
export const BACK_SIDE = 140;
const MAP_PAD = 24;
const LABEL_HALF = 64;

export interface WorkflowProblem {
  code: string;
  params: Record<string, string>;
  stepId?: string;
  arrowIndex?: number;
}

/** The problems the engine would refuse `input` for (`check_workflow`). Which
 * AI companies the bots use is never one of them, nor which bots the Delivery
 * setup chose: that is advice (`workflowAdvice`). */
export function workflowProblems(
  input: NewWorkflow,
  roster: Roster,
  otherNames: string[],
): WorkflowProblem[] {
  const out: WorkflowProblem[] = [];
  const add = (
    code: string,
    params: Record<string, string> = {},
    stepId?: string,
    arrowIndex?: number,
  ) => {
    const p: WorkflowProblem = { code, params };
    if (stepId !== undefined) p.stepId = stepId;
    if (arrowIndex !== undefined) p.arrowIndex = arrowIndex;
    out.push(p);
  };
  const def = input.def;
  const ids = new Set<string>();
  let badDefinition = !(def.version >= 1 && def.version <= FORMAT);
  for (const s of def.steps) {
    if (s.id === "" || s.id === START || s.id === DONE || ids.has(s.id))
      badDefinition = true;
    ids.add(s.id);
  }
  if (badDefinition) add("workflowBadDefinition");

  const name = input.name.trim();
  if (name === "") add("workflowNameRequired");
  if ([...input.name].length > LIMITS.name)
    add("workflowNameTooLong", { max: String(LIMITS.name) });
  if (
    name !== "" &&
    otherNames.some((n) => n.trim().toLowerCase() === name.toLowerCase())
  ) {
    add("workflowNameTaken", { name });
  }
  if ([...input.when_to_use].length > LIMITS.when)
    add("workflowWhenTooLong", { max: String(LIMITS.when) });
  if (def.steps.length === 0) add("workflowNoSteps");
  if (def.steps.length > LIMITS.steps)
    add("workflowTooManySteps", { max: String(LIMITS.steps) });

  const names = new Set<string>();
  for (const s of def.steps) {
    const n = s.name.trim();
    if (n === "") add("workflowStepNameRequired", {}, s.id);
    if ([...n].length > LIMITS.stepName)
      add(
        "workflowStepNameTooLong",
        { step: n, max: String(LIMITS.stepName) },
        s.id,
      );
    if (n.toLowerCase() === DONE) add("workflowStepNameReserved", {}, s.id);
    if (n !== "") {
      if (names.has(n.toLowerCase()))
        add("workflowStepNameTaken", { name: n }, s.id);
      names.add(n.toLowerCase());
    }
    if (!isApproval(s) && s.role && s.bot_id !== "")
      add("workflowStepRoleAndBot", { step: n }, s.id);
    // A step that takes its bot from a Delivery role has none of its own.
    else if (!isApproval(s) && !s.role && !roster.has(s.bot_id))
      add("workflowStepNoBot", { step: n }, s.id);
    if (!isApproval(s) && s.instructions.trim() === "")
      add("workflowStepInstructionsRequired", { step: n }, s.id);
    s.arrows.forEach((a, i) => {
      if (a.to !== DONE && !ids.has(a.to))
        add("workflowArrowTarget", { step: n }, s.id, i);
    });
    if (s.arrows.length > 1) {
      const seen = new Set<string>();
      s.arrows.forEach((a, i) => {
        const o = (a.outcome ?? "").trim();
        if (o === "")
          return add("workflowOutcomeRequired", { step: n }, s.id, i);
        if ([...o].length > LIMITS.outcome)
          add(
            "workflowOutcomeTooLong",
            { step: n, max: String(LIMITS.outcome) },
            s.id,
            i,
          );
        if (/[\n\r]/.test(o)) add("workflowOutcomeLine", { step: n }, s.id, i);
        if (seen.has(o.toLowerCase()))
          add("workflowOutcomeTaken", { step: n, outcome: o }, s.id, i);
        seen.add(o.toLowerCase());
      });
    }
    if (s.arrows.length > LIMITS.arrows)
      add(
        "workflowTooManyArrows",
        { step: n, max: String(LIMITS.arrows) },
        s.id,
      );
    for (const p of gateProblems(def, s)) out.push(p);
  }

  const first = def.steps.find((s) => s.id === def.start);
  if (!first) {
    add("workflowNoStart");
    return out;
  }
  if (isApproval(first)) add("workflowApprovalStart", {}, first.id);
  const seen = new Set<string>([first.id]);
  const queue = [first];
  for (let s = queue.shift(); s; s = queue.shift()) {
    for (const a of s.arrows) {
      const next = def.steps.find((x) => x.id === a.to);
      if (next && !seen.has(next.id)) {
        seen.add(next.id);
        queue.push(next);
      }
    }
  }
  for (const s of def.steps) {
    if (!seen.has(s.id))
      add("workflowUnreachable", { step: s.name.trim() }, s.id);
  }
  return out;
}

/** The gate rules of one step, after its common checks
 * (`gates::check_step`). */
function gateProblems(def: WorkflowDef, s: WorkflowStep): WorkflowProblem[] {
  const out: WorkflowProblem[] = [];
  const step = s.name.trim();
  const add = (
    code: string,
    params: Record<string, string>,
    arrowIndex?: number,
  ) => {
    const p: WorkflowProblem = { code, params, stepId: s.id };
    if (arrowIndex !== undefined) p.arrowIndex = arrowIndex;
    out.push(p);
  };
  if (isApproval(s)) {
    if (s.bot_id !== "" || s.role || reportsVerdict(s) || s.independent_of?.length) {
      add("workflowBadDefinition", {});
      return out;
    }
    const approved = s.arrows.findIndex((a) => labeled(a, APPROVED));
    const changes = s.arrows.findIndex((a) => labeled(a, CHANGES_REQUESTED));
    if (s.arrows.length === 2 && approved >= 0 && changes >= 0) {
      if (s.arrows[changes].to === DONE)
        add("workflowApprovalToDone", { step }, changes);
      return out;
    }
    const strays = s.arrows.flatMap((a, i) =>
      APPROVAL_WORDS.some((w) => labeled(a, w)) ? [] : [i],
    );
    if (strays.length === 0) add("workflowApprovalArrows", { step });
    for (const i of strays) add("workflowApprovalArrows", { step }, i);
    return out;
  }
  const passedAlone = s.arrows.length === 1 && label(s.arrows[0]) === "";
  if (reportsVerdict(s) && !passedAlone) {
    s.arrows.forEach((a, i) => {
      const outcome = label(a);
      // An unnamed arrow among several already has its own problem.
      if (outcome === "" && s.arrows.length > 1) return;
      if (!VERDICTS.some((v) => labeled(a, v)))
        add("workflowVerdictArrow", { step, outcome }, i);
    });
  }
  if (s.verdict?.covers_approved && s.verdict.evidence !== "receipt")
    add("workflowCoverageNeedsReceipt", { step });
  if (s.verdict?.proves && s.verdict.evidence !== "receipt")
    add("workflowProofNeedsReceipt", { step });
  if (s.review) {
    const maker = otherBotStep(def, s, s.review.maker);
    if (!maker) add("workflowReviewTarget", { step });
    else if (
      followVerdict(s, PASSED) === null ||
      followVerdict(s, CHANGES_NEEDED) !== maker.id
    )
      add("workflowReviewArrows", { step, maker: maker.name.trim() });
    const rounds = s.review.max_rounds;
    if (!Number.isInteger(rounds) || rounds < 1 || rounds > LIMITS.reviewRounds)
      add("workflowReviewRounds", { step, max: String(LIMITS.reviewRounds) });
  }
  // The step it should differ from is another bot step. Which AI companies
  // their bots use is advice only (`workflowAdvice`).
  if ((s.independent_of ?? []).some((id) => !otherBotStep(def, s, id)))
    add("workflowIndependentTarget", { step });
  return out;
}

const sameAdvice = (a: WorkflowProblem, b: WorkflowProblem) =>
  a.code === b.code &&
  a.stepId === b.stepId &&
  JSON.stringify(a.params) === JSON.stringify(b.params);

/** The advice on `s` and the step it should differ from, `other`
 * (`gates::advice`): two steps of one role always share its bot; else a bot
 * whose company Sonata can't tell, or the one company both bots use. None
 * while their bots differ, or while a bot is not in `roster`: a missing bot is
 * a problem of its own, and a role with no bot yet waits. */
function pairAdvice(
  s: WorkflowStep,
  other: WorkflowStep,
  roster: Roster,
  roles: DeliveryRoles | null,
): WorkflowProblem | null {
  const step = s.name.trim();
  if (s.role && other.role === s.role) {
    const params = { step, other: other.name.trim(), role: s.role };
    return { code: "workflowSameRole", params, stepId: s.id };
  }
  const mine = roster.get(botOf(s, roles));
  const theirs = roster.get(botOf(other, roles));
  if (!mine || !theirs) return null;
  const unknown = (of: WorkflowStep, bot: string): WorkflowProblem => ({
    code: "workflowVendorUnknown",
    params: { step: of.name.trim(), bot },
    stepId: of.id,
  });
  if (mine.vendor === null) return unknown(s, mine.handle);
  if (theirs.vendor === null) return unknown(other, theirs.handle);
  if (theirs.vendor !== mine.vendor) return null;
  const params = { step, other: other.name.trim(), vendor: vendorName(mine.vendor) };
  return { code: "workflowSameVendor", params, stepId: s.id };
}

/** The advice on the "different AI company" rules of `s`, with the bots as
 * `roster` has them and a role step's bot as `roles` chose it, each once. A
 * step it names that is not another bot step is a problem of its own
 * (`workflowIndependentTarget`). Advice never stops a save or a run. */
export function companyProblems(
  def: WorkflowDef,
  roster: Roster,
  s: WorkflowStep,
  roles: DeliveryRoles | null = null,
): WorkflowProblem[] {
  if (isApproval(s)) return [];
  const out: WorkflowProblem[] = [];
  for (const id of s.independent_of ?? []) {
    const other = otherBotStep(def, s, id);
    const advice = other && pairAdvice(s, other, roster, roles);
    if (advice && !out.some((p) => sameAdvice(p, advice))) out.push(advice);
  }
  return out;
}

/** Advice on every "different AI company" rule of `def` its bots break
 * (`gates::company_advice`), each once, with the step to mark: two steps of
 * one role, a bot whose company Sonata can't tell, or one company both bots
 * use. `roles` are the bots the Delivery setup chose for the steps that take
 * theirs from a role. The rule only advises: a workflow with advice saves and
 * runs, so a team with bots of one AI company can work. */
export function workflowAdvice(
  def: WorkflowDef,
  roster: Roster,
  roles: DeliveryRoles | null = null,
): WorkflowProblem[] {
  const all = def.steps.flatMap((s) => companyProblems(def, roster, s, roles));
  return all.filter((p, i) => all.findIndex((o) => sameAdvice(o, p)) === i);
}

type RuleBot = Pick<BotView, "id" | "handle" | "provider" | "model">;

/** A warning of the bot editor: a `botForm.` text and its params. */
export interface CompanyWarning {
  key: string;
  params: Record<string, string>;
}

/** Each "different AI company" rule of `def` on its own: a step that names
 * one step it should not share a company with. */
const workflowRules = (def: WorkflowDef): WorkflowStep[] =>
  def.steps.flatMap((s) =>
    (s.independent_of ?? []).map((id) => ({ ...s, independent_of: [id] })),
  );

/** Each company rule of the Delivery roles on its own: the writer with the
 * reviewer, and the writer with the tester. */
const rolePairs = (roles: Record<Role, string>): Record<Role, string>[] => [
  { ...roles, qa: "" },
  { ...roles, reviewer: "" },
];

/** What a rule breaks with the edited bots, unless it was broken already
 * with the saved ones. */
const newlyBroken = <B, T>(broken: (bots: B) => T[], saved: B, edited: B) =>
  broken(saved).length > 0 ? [] : broken(edited);

const warning = (
  key: string,
  params: Record<string, string>,
): CompanyWarning => ({ key: `botForm.${key}`, params });

/** The rules of the project's `workflows` that the `edited` bots newly
 * break. */
function workflowWarnings(
  workflows: Pick<Workflow, "name" | "def">[],
  saved: RuleBot[],
  edited: RuleBot[],
): CompanyWarning[] {
  const [was, now] = [rosterOf(saved), rosterOf(edited)];
  return workflows.flatMap(({ name, def }) =>
    workflowRules(def).flatMap((rule) =>
      newlyBroken((r: Roster) => companyProblems(def, r, rule), was, now).map(
        ({ code, params }) =>
          code === "workflowSameVendor"
            ? warning("companyRuleBreaks", { workflow: name.trim(), ...params })
            : warning("companyRuleUnknown", { bot: params.bot }),
      ),
    ),
  );
}

/** The rules of the Delivery roles (`roleProblems`) that the `edited` bots
 * newly break. */
function deliveryWarnings(
  delivery: DeliverySettings | null,
  saved: RuleBot[],
  edited: RuleBot[],
): CompanyWarning[] {
  const handle = (id: string) => saved.find((b) => b.id === id)?.handle ?? "";
  return rolePairs(draftOf(delivery, saved).roles).flatMap((pair) =>
    newlyBroken((b: RuleBot[]) => roleProblems(pair, b), saved, edited).map(
      ({ code, params }) =>
        code === "deliveryRoleVendorUnknown"
          ? warning("companyRuleUnknown", { bot: params.bot })
          : warning("deliveryRoleBreaks", {
              bot: handle(pair.writer),
              other: handle(pair.reviewer || pair.qa),
              vendor: params.vendor,
            }),
    ),
  );
}

/** The "different AI company" rules that saving `draft` as `bot` would break:
 * in the project's `workflows`, and between the Delivery setup's bots. A
 * rule the saved bot breaks already is not blamed on the edit, and an
 * unknown company is told once. The warnings only advise: the edit may be
 * saved anyway, and runs and deliveries go on with it. */
export function companyRuleWarnings(
  bot: RuleBot,
  draft: Pick<BotDraft, "provider" | "model">,
  workflows: Pick<Workflow, "name" | "def">[],
  bots: RuleBot[],
  delivery: DeliverySettings | null,
): CompanyWarning[] {
  const others = bots.filter((b) => b.id !== bot.id);
  const model = draft.model.trim() || null;
  const saved = [...others, bot];
  const edited = [...others, { ...bot, provider: draft.provider, model }];
  const all = [
    ...workflowWarnings(workflows, saved, edited),
    ...deliveryWarnings(delivery, saved, edited),
  ];
  const text = (w: CompanyWarning) => JSON.stringify([w.key, w.params]);
  return all.filter((w, i) => all.findIndex((o) => text(o) === text(w)) === i);
}

export function newStepId(def: WorkflowDef): string {
  const used = new Set(def.steps.map((s) => s.id));
  let k = 1;
  while (used.has(`s${k}`)) k++;
  return `s${k}`;
}

export function addStep(
  def: WorkflowDef,
  botId: string,
  pos: WorkflowPos,
): WorkflowDef {
  const id = newStepId(def);
  const step: WorkflowStep = {
    id,
    name: `Step ${id.slice(1)}`,
    bot_id: botId,
    instructions: "",
    arrows: [],
    pos,
  };
  return { ...def, steps: [...def.steps, step] };
}

export function connect(
  def: WorkflowDef,
  from: string,
  to: string,
): WorkflowDef {
  if (from === START) return to === DONE ? def : { ...def, start: to };
  return {
    ...def,
    steps: def.steps.map((s) =>
      s.id !== from || s.arrows.some((a) => a.to === to)
        ? s
        : { ...s, arrows: [...s.arrows, { to, outcome: newWord(def, s, to) }] },
    ),
  };
}

/** The ids of the steps with an arrow into `id`. */
function leadingTo(def: WorkflowDef, id: string): string[] {
  return def.steps
    .filter((p) => p.id !== id && p.arrows.some((a) => a.to === id))
    .map((p) => p.id);
}

/** The word a new arrow of `s` to `to` gets: an arrow back, to the step that
 * made the work, asks for changes; any other takes the first word still free.
 * Null for free text, or when every word is taken. */
function newWord(
  def: WorkflowDef,
  s: WorkflowStep,
  to: string,
): string | null {
  const words = arrowWords(s);
  if (!words) return null;
  const free = words.filter((w) => !s.arrows.some((a) => labeled(a, w)));
  const back = isApproval(s) ? CHANGES_REQUESTED : CHANGES_NEEDED;
  const isBack =
    to !== DONE &&
    (s.review?.maker === to || leadingTo(def, s.id).includes(to));
  if (isBack && free.includes(back)) return back;
  return free.find((w) => !(w === CHANGES_REQUESTED && to === DONE)) ?? null;
}

/** `s` without the checks that name step `id`. */
function forgetting(s: WorkflowStep, id: string): WorkflowStep {
  if (s.review?.maker !== id && !s.independent_of?.includes(id)) return s;
  const independent_of = s.independent_of?.filter((x) => x !== id);
  const out = { ...s, independent_of };
  if (out.review?.maker === id) delete out.review;
  return withoutEmptyGates(out);
}

export function removeStep(def: WorkflowDef, id: string): WorkflowDef {
  return {
    ...def,
    start: def.start === id ? null : def.start,
    steps: def.steps
      .filter((s) => s.id !== id)
      .map((s) =>
        forgetting({ ...s, arrows: s.arrows.filter((a) => a.to !== id) }, id),
      ),
  };
}

/** Who does step `id`: a bot, or the user, who approves. "You approve" clears
 * the bot and the checks, and labels the arrows Approved and Changes
 * requested: an arrow back to a step before asks for changes, and one back
 * there is added when no arrow fits. */
export function setWho(
  def: WorkflowDef,
  id: string,
  who: "bot" | "approval",
): WorkflowDef {
  const s = def.steps.find((x) => x.id === id);
  if (!s) return def;
  if (who === "bot") {
    const { kind: _, ...bot } = s;
    return { ...def, steps: def.steps.map((x) => (x.id === id ? bot : x)) };
  }
  const before = leadingTo(def, id);
  const arrows = s.arrows.map((a) => ({ ...a }));
  const wordAt = (i: number) =>
    APPROVAL_WORDS.find((w) => labeled(arrows[i], w));
  let approved = arrows.findIndex((_, i) => wordAt(i) === APPROVED);
  let changes = arrows.findIndex((_, i) => wordAt(i) === CHANGES_REQUESTED);
  const free = (i: number) =>
    i !== approved && i !== changes && wordAt(i) === undefined;
  if (changes < 0)
    changes = arrows.findIndex((a, i) => free(i) && before.includes(a.to));
  if (approved < 0) approved = arrows.findIndex((_, i) => free(i));
  if (changes < 0)
    changes = arrows.findIndex((a, i) => free(i) && a.to !== DONE);
  if (approved >= 0) arrows[approved].outcome = APPROVED;
  if (changes >= 0) arrows[changes].outcome = CHANGES_REQUESTED;
  else if (before.length > 0)
    arrows.push({ to: before[0], outcome: CHANGES_REQUESTED });
  const {
    automatic_child_review: _a,
    plan_review: _p,
    verdict: _v,
    review: _r,
    independent_of: _i,
    role: _ro,
    ...rest
  } = s;
  const approval: WorkflowStep = {
    ...rest,
    bot_id: "",
    arrows,
    kind: "approval",
  };
  return {
    ...def,
    steps: def.steps.map((x) => (x.id === id ? approval : forgetting(x, id))),
  };
}

/** Step `id` reviews step `maker`, or nothing. Choosing a step adds or moves
 * the Changes needed arrow back to it, labels the way on Passed, turns on the
 * verdict and asks for another AI company than it. */
export function applyReview(
  def: WorkflowDef,
  id: string,
  maker: string | null,
): WorkflowDef {
  return {
    ...def,
    steps: def.steps.map((s) => {
      if (s.id !== id) return s;
      if (maker === null) {
        const { review: _, ...rest } = s;
        return rest;
      }
      const arrows = s.arrows.map((a) => ({ ...a }));
      const back = arrows.findIndex((a) => a.to === maker);
      const loop = arrows.findIndex((a) => labeled(a, CHANGES_NEEDED));
      if (back >= 0) {
        arrows[back].outcome = CHANGES_NEEDED;
        if (loop >= 0 && loop !== back) arrows.splice(loop, 1);
      } else if (loop >= 0) arrows[loop].to = maker;
      else arrows.push({ to: maker, outcome: CHANGES_NEEDED });
      if (!arrows.some((a) => labeled(a, PASSED))) {
        const ahead = arrows.find(
          (a) => a.to !== maker && !VERDICTS.some((v) => labeled(a, v)),
        );
        if (ahead) ahead.outcome = PASSED;
      }
      const others = s.independent_of ?? [];
      const max_rounds = s.review?.max_rounds ?? REVIEW_ROUNDS_DEFAULT;
      return {
        ...s,
        arrows,
        verdict: s.verdict ?? { evidence: "none" },
        // The loop keeps its other settings, such as `lessons`, when it moves to another step.
        review: { ...s.review, maker, max_rounds },
        independent_of: others.includes(maker) ? others : [...others, maker],
      };
    }),
  };
}

function withArrows(
  def: WorkflowDef,
  from: string,
  change: (arrows: WorkflowArrow[]) => WorkflowArrow[],
): WorkflowDef {
  return {
    ...def,
    steps: def.steps.map((s) =>
      s.id === from ? { ...s, arrows: change(s.arrows) } : s,
    ),
  };
}

export function removeArrow(
  def: WorkflowDef,
  from: string,
  index: number,
): WorkflowDef {
  return withArrows(def, from, (arrows) =>
    arrows.filter((_, i) => i !== index),
  );
}

export function setOutcome(
  def: WorkflowDef,
  from: string,
  index: number,
  text: string,
): WorkflowDef {
  return withArrows(def, from, (arrows) =>
    arrows.map((a, i) => (i === index ? { ...a, outcome: text } : a)),
  );
}

export function movedTo(
  def: WorkflowDef,
  nodeId: string,
  pos: WorkflowPos,
): WorkflowDef {
  if (nodeId === START) return { ...def, start_pos: pos };
  if (nodeId === DONE) return { ...def, done_pos: pos };
  return {
    ...def,
    steps: def.steps.map((s) => (s.id === nodeId ? { ...s, pos } : s)),
  };
}

export function tidy(def: WorkflowDef): WorkflowDef {
  const g = new dagre.graphlib.Graph();
  g.setGraph({ rankdir: "TB", ranksep: RANKSEP, nodesep: NODESEP });
  g.setDefaultEdgeLabel(() => ({}));
  g.setNode(START, { width: END_W, height: END_H });
  g.setNode(DONE, { width: END_W, height: END_H });
  for (const s of def.steps) g.setNode(s.id, { width: STEP_W, height: STEP_H });
  const known = new Set(def.steps.map((s) => s.id));
  if (def.start && known.has(def.start)) g.setEdge(START, def.start);
  for (const s of def.steps) {
    for (const a of s.arrows)
      if (a.to === DONE || known.has(a.to)) g.setEdge(s.id, a.to);
  }
  dagre.layout(g);
  const at = (id: string, w: number, h: number): WorkflowPos => {
    const n = g.node(id);
    return { x: Math.round(n.x - w / 2), y: Math.round(n.y - h / 2) };
  };
  return {
    ...def,
    start_pos: at(START, END_W, END_H),
    done_pos: at(DONE, END_W, END_H),
    steps: def.steps.map((s) => ({ ...s, pos: at(s.id, STEP_W, STEP_H) })),
  };
}

export function needsLayout(def: WorkflowDef): boolean {
  return (
    def.start_pos === null ||
    def.done_pos === null ||
    def.steps.some((s) => s.pos === null)
  );
}

export function placeMissing(def: WorkflowDef): WorkflowDef {
  const anyPlaced =
    def.start_pos !== null ||
    def.done_pos !== null ||
    def.steps.some((s) => s.pos !== null);
  if (!anyPlaced) return tidy(def);

  const placed = new Map<string, { pos: WorkflowPos; w: number; h: number }>();
  const note = (id: string, pos: WorkflowPos | null, w: number, h: number) => {
    if (pos) placed.set(id, { pos, w, h });
  };
  note(START, def.start_pos, END_W, END_H);
  note(DONE, def.done_pos, END_W, END_H);
  for (const s of def.steps) note(s.id, s.pos, STEP_W, STEP_H);

  const free = (p: WorkflowPos, w: number, h: number): WorkflowPos => {
    const q = { ...p };
    const overlaps = () =>
      [...placed.values()].some(
        (n) =>
          q.x < n.pos.x + n.w &&
          n.pos.x < q.x + w &&
          q.y < n.pos.y + n.h &&
          n.pos.y < q.y + h,
      );
    while (overlaps()) q.x += w + NODESEP;
    return q;
  };
  const put = (
    id: string,
    p: WorkflowPos,
    w: number,
    h: number,
  ): WorkflowPos => {
    const pos = free(p, w, h);
    placed.set(id, { pos, w, h });
    return pos;
  };

  const steps = def.steps.map((s) => {
    if (s.pos) return s;
    const from = def.steps.find(
      (p) => placed.has(p.id) && p.arrows.some((a) => a.to === s.id),
    );
    const pred = from
      ? placed.get(from.id)
      : def.start === s.id
        ? placed.get(START)
        : undefined;
    if (pred)
      return {
        ...s,
        pos: put(
          s.id,
          {
            x: pred.pos.x + (pred.w - STEP_W) / 2,
            y: pred.pos.y + pred.h + RANKSEP,
          },
          STEP_W,
          STEP_H,
        ),
      };
    const nodes = [...placed.values()];
    const x = Math.max(...nodes.map((n) => n.pos.x + n.w)) + NODESEP;
    const y = Math.min(...nodes.map((n) => n.pos.y));
    return { ...s, pos: put(s.id, { x, y }, STEP_W, STEP_H) };
  });

  let start_pos = def.start_pos;
  if (!start_pos) {
    const first = steps.find((s) => s.id === def.start)?.pos ?? steps[0]?.pos;
    start_pos = put(
      START,
      {
        x: (first?.x ?? 0) + (STEP_W - END_W) / 2,
        y: (first?.y ?? 0) - END_H - RANKSEP,
      },
      END_W,
      END_H,
    );
  }
  let done_pos = def.done_pos;
  if (!done_pos) {
    const nodes = [...placed.values()].filter((n) => n.pos !== def.done_pos);
    const bottom = Math.max(...nodes.map((n) => n.pos.y + n.h));
    const last = nodes.find((n) => n.pos.y + n.h === bottom)!;
    done_pos = put(
      DONE,
      { x: last.pos.x + (last.w - END_W) / 2, y: bottom + RANKSEP },
      END_W,
      END_H,
    );
  }
  return { ...def, steps, start_pos, done_pos };
}

export interface MapBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

export function mapBounds(def: WorkflowDef): MapBox {
  const boxes = new Map<string, MapBox>();
  const note = (id: string, pos: WorkflowPos | null, w: number, h: number) => {
    if (pos) boxes.set(id, { x: pos.x, y: pos.y, width: w, height: h });
  };
  note(START, def.start_pos, END_W, END_H);
  note(DONE, def.done_pos, END_W, END_H);
  for (const s of def.steps) note(s.id, s.pos, STEP_W, STEP_H);
  const all = [...boxes.values()];
  if (all.length === 0)
    return {
      x: -MAP_PAD,
      y: -MAP_PAD,
      width: 2 * MAP_PAD,
      height: 2 * MAP_PAD,
    };
  const left = Math.min(...all.map((b) => b.x));
  const top = Math.min(...all.map((b) => b.y));
  let right = Math.max(...all.map((b) => b.x + b.width));
  const bottom = Math.max(...all.map((b) => b.y + b.height));
  for (const s of def.steps) {
    const from = boxes.get(s.id);
    for (const a of s.arrows) {
      const to = boxes.get(a.to);
      if (!from || !to || to.y >= from.y + from.height) continue;
      const side =
        Math.max(from.x + from.width / 2, to.x + to.width / 2) + BACK_SIDE;
      right = Math.max(right, side + (a.outcome ? LABEL_HALF : 0));
    }
  }
  return {
    x: left - MAP_PAD,
    y: top - MAP_PAD,
    width: right - left + 2 * MAP_PAD,
    height: bottom - top + 2 * MAP_PAD,
  };
}

export function stepCentre(def: WorkflowDef, id: string): WorkflowPos | null {
  const pos = def.steps.find((s) => s.id === id)?.pos;
  return pos ? { x: pos.x + STEP_W / 2, y: pos.y + STEP_H / 2 } : null;
}

export function mapViewport(
  bounds: MapBox,
  focus: WorkflowPos | null,
  view: { width: number; height: number },
): { x: number; y: number; zoom: number } {
  const zoom = Math.min(1, view.width / bounds.width);
  const x = (view.width - bounds.width * zoom) / 2 - bounds.x * zoom;
  const tall = bounds.height * zoom;
  if (tall <= view.height)
    return { x, y: (view.height - tall) / 2 - bounds.y * zoom, zoom };
  const top = -bounds.y * zoom;
  const end = view.height - (bounds.y + bounds.height) * zoom;
  const want = focus ? view.height / 2 - focus.y * zoom : top;
  return { x, y: Math.min(top, Math.max(end, want)), zoom };
}

export interface FlowNodeData extends Record<string, unknown> {
  name: string;
  handle: string;
  color: string;
  problem: boolean;
  approval: boolean;
  /** The Delivery role the step takes its bot from. */
  role?: Role | null;
}

/** The words of an approval or verdict arrow in the user's language; any
 * other outcome as written. */
function arrowLabel(s: WorkflowStep, a: WorkflowArrow, t?: Translate): string {
  const word = t && arrowWord(s, a);
  if (!word) return a.outcome ?? "";
  return t(isApproval(s) ? `approval.${word}` : `verdict.${word}`);
}

export function toFlow(
  def: WorkflowDef,
  bots: BotView[],
  problems: WorkflowProblem[],
  t?: Translate,
  roles: DeliveryRoles | null = null,
): { nodes: GraphNode<FlowNodeData>[]; edges: GraphEdge[] } {
  const bad = new Set(
    problems
      .map((p) => p.stepId)
      .filter((id): id is string => id !== undefined),
  );
  const zero = { x: 0, y: 0 };
  const end = (id: string, pos: WorkflowPos | null): GraphNode<FlowNodeData> => ({
    id,
    type: id,
    position: pos ?? zero,
    data: { name: "", handle: "", color: "", problem: false, approval: false },
  });
  const nodes: GraphNode<FlowNodeData>[] = [
    end(START, def.start_pos),
    end(DONE, def.done_pos),
  ];
  for (const s of def.steps) {
    const id = botOf(s, roles);
    const bot = id ? bots.find((b) => b.id === id) : undefined;
    nodes.push({
      id: s.id,
      type: "step",
      position: s.pos ?? zero,
      data: {
        name: s.name,
        handle: bot?.handle ?? "",
        color: bot?.color ?? "",
        problem: bad.has(s.id),
        approval: isApproval(s),
        role: s.role ?? null,
      },
    });
  }
  const edges: GraphEdge[] = [];
  if (def.start)
    edges.push({ id: `${START}:0`, source: START, target: def.start });
  for (const s of def.steps) {
    s.arrows.forEach((a, i) => {
      const edge: GraphEdge = { id: `${s.id}:${i}`, source: s.id, target: a.to };
      if (a.outcome) edge.label = arrowLabel(s, a, t);
      edges.push(edge);
    });
  }
  return { nodes, edges };
}

/** What the run map highlights: each step's visits, and the arrows the run
 * took. `overrides` are the review visits the user went on past with
 * Continue anyway, which took their passed arrow. */
/** A step on the run map: how many times it ran, whether it runs now, and
 * `skipped` when Sonata skipped its latest visit, a review the task asked to
 * skip. */
export type RunMapStep = { visits: number; current: boolean; skipped?: true };

/** Sonata skipped this review: the task asked for none and the writer's own
 * test run stood in for it. It is recorded as passed, with outcome `skipped`. */
export function skippedVisit(v: Visit): boolean {
  return v.verdict != null && v.outcome === "skipped";
}

export function runMapState(
  def: WorkflowDef,
  visits: Visit[],
  overrides: string[],
): {
  steps: Record<string, RunMapStep>;
  taken: Set<string>;
} {
  const ordered = [...visits].sort((a, b) => a.ord - b.ord);
  const steps: Record<string, RunMapStep> = {};
  const taken = new Set<string>();
  /** `to` is the next visit's step, or Done after the last visit. A
   * verdict takes its own arrow, passed after Continue anyway; when the user
   * sent the run elsewhere, the arrow to where it went. */
  const arrowOf = (v: Visit, to: string, last: boolean): string | null => {
    const s = def.steps.find((x) => x.id === v.step_id);
    if (!s) return null;
    let i = -1;
    if (v.verdict != null) {
      i = verdictArrow(s, overrides.includes(v.id) ? PASSED : v.verdict);
      if (i < 0 || s.arrows[i].to !== to)
        i = last ? -1 : s.arrows.findIndex((a) => a.to === to);
      return i < 0 ? null : `${s.id}:${i}`;
    }
    if (s.arrows.length === 1) i = 0;
    else if (v.outcome !== null) {
      const o = v.outcome.trim().toLowerCase();
      i = s.arrows.findIndex(
        (a) => (a.outcome ?? "").trim().toLowerCase() === o,
      );
    }
    if (i < 0) i = s.arrows.findIndex((a) => a.to === to);
    return i < 0 ? null : `${s.id}:${i}`;
  };
  ordered.forEach((v, k) => {
    const entry = (steps[v.step_id] ??= { visits: 0, current: false });
    entry.visits += 1;
    if (v.ended_at === null) entry.current = true;
    if (skippedVisit(v)) entry.skipped = true;
    else delete entry.skipped;
    if (k === 0 && def.start === v.step_id) taken.add(`${START}:0`);
    const next = ordered[k + 1];
    if (next) {
      const id = arrowOf(v, next.step_id, false);
      if (id) taken.add(id);
    } else if (v.ended_at !== null) {
      const id = arrowOf(v, DONE, true);
      const s = def.steps.find((x) => x.id === v.step_id);
      if (id && s && s.arrows[Number(id.split(":")[1])]?.to === DONE)
        taken.add(id);
    }
  });
  return { steps, taken };
}

export function glanceLine(g: RunGlance, t: Translate): string {
  if (!g.step) return g.name;
  const who = g.handle ? `${g.step} (@${g.handle})` : g.step;
  if (g.round) {
    const line = t("workflow.cardLineFirst", { name: g.name, step: who });
    const { round, max } = g.round;
    return `${line} · ${t("board.workflowRound", { round, max })}`;
  }
  const key = g.visit > 1 ? "workflow.cardLine" : "workflow.cardLineFirst";
  return t(key, { name: g.name, step: who, visit: g.visit });
}

/** A verdict as the user reads it. */
const verdictWord = (verdict: Verdict, t: Translate) =>
  t(`verdict.${verdict}`);

/** Of the two steps an earlier version of Sonata paused a run on over their bots' AI companies, the one whose bot
 * was removed, if one was: the bot is gone, not of an unknown company. `own`: the paused step's bot, which Check
 * again replaces only for a step that takes its bot from a Delivery role (`g.role`); else the run can't go on, and
 * Check again would only pause it again as `bot_missing`. `other`: the bot of the step it should differ from; the
 * paused step still has its bot, so Check again opens it and the run goes on. */
function removedBot(g: RunGlance): "own" | "other" | null {
  const pair = g.independence;
  if (pair === null || pair.now.kind !== "unknown" || pair.now.bot !== "") return null;
  return pair.bot === "" ? "own" : "other";
}

/** Whether Check again can move on a run an earlier version of Sonata paused on two steps' AI companies: always,
 * but when the paused step's own bot was removed and no Delivery role gives it another. */
export function checksAgain(g: RunGlance): boolean {
  return !(removedBot(g) === "own" && !g.role);
}

/** What a paused run waits for, in the user's words; "" while it goes on. Only a run an earlier version of Sonata
 * paused can wait on two steps' AI companies (`not_independent`): Check again goes on with it, unless the paused
 * step's own bot was removed (`checksAgain`). */
export function pauseText(g: RunGlance, t: Translate): string {
  const { pause } = g;
  if (pause === null) return "";
  const step = g.step ?? "";
  switch (pause.kind) {
    case "approval":
      return t("board.workflowPaused_approval", {
        step: g.approval?.step ?? step,
      });
    case "decision":
      return t("board.workflowPaused_decision", {
        step: g.decision?.step ?? step,
      });
    case "review_rounds": {
      const { round, max } = g.round ?? {
        round: pause.rounds,
        max: pause.rounds,
      };
      return t("board.workflowPaused_review_rounds", { round, max });
    }
    case "verdict":
      return t("board.workflowPaused_verdict", {
        step,
        verdict: verdictWord(pause.verdict, t),
      });
    case "not_independent": {
      const pair = g.independence;
      const names = { step: pair?.step ?? step, other: pair?.other ?? "" };
      const now = pair?.now;
      if (now?.kind === "same_company")
        return t("board.workflowPaused_not_independent", {
          ...names,
          vendor: now.vendor,
        });
      if (now?.kind === "fixed")
        return t("board.workflowPaused_not_independent_fixed", names);
      const removed = removedBot(g);
      if (removed === "own" && g.role)
        return t("board.workflowPaused_bot_missing_role", {
          role: t(`deliverySetup.${g.role}`),
        });
      if (removed === "own")
        return t("board.workflowPaused_not_independent_removed", {
          step: names.step,
        });
      if (removed === "other")
        return t("board.workflowPaused_not_independent_earlier", {
          step: names.step,
        });
      return t("board.workflowPaused_not_independent_unknown", {
        ...names,
        bot: now?.bot ?? "",
      });
    }
    case "bot_missing":
      if (g.role)
        return t("board.workflowPaused_bot_missing_role", {
          role: t(`deliverySetup.${g.role}`),
        });
      return t("board.workflowPaused_bot_missing", { step });
    default:
      return t(`board.workflowPaused_${pause.kind}`, { step });
  }
}
