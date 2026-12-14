import type {
  Bot,
  BotView,
  CheckItem,
  CheckItemName,
  CreateBotInput,
  DeliveryProblem,
  DeliveryRole,
  DeliverySettings,
  DeliverySettingsInput,
  Forge,
  Provider,
  SetupCheck,
  Workflow,
  WorkflowStep,
} from "./api";
import { draftOf as botDraftOf, editNotes, effortFor } from "./botForm";
import { isApproval, rosterOf, usesRoles, vendorName, vendorOf, workflowAdvice, type WorkflowProblem } from "./workflows";

/** The Delivery bots: the one that writes the code, the one that reviews it and the one that tests the result. */
export type Role = DeliveryRole;
export const ROLES: Role[] = ["writer", "reviewer", "qa"];

/** The Development pack's routes, by the names it installs them under, in the pack's order (`routes.json`). */
export const ROUTES = ["Dev: Quick fix", "Dev: Fix a defect", "Dev: Feature", "Dev: Large feature"];
/** The routes a project needs before it starts deliveries: the pack's earlier three. A project that installed the
 * pack before Dev: Fix a defect has them, and gets that route when it updates the pack. */
const REQUIRED_ROUTES = ["Dev: Quick fix", "Dev: Feature", "Dev: Large feature"];
/** The route a new delivery starts with: the PM agrees the spec before the code changes. */
export const NEW_DELIVERY_ROUTE = "Dev: Feature";
/** Whether the project has the routes it needs to start deliveries (`REQUIRED_ROUTES`). */
export const hasRoutes = (workflows: Pick<Workflow, "name">[]) =>
  REQUIRED_ROUTES.every((route) => workflows.some((w) => w.name === route));
/** `workflows` with the pack's routes first, in the pack's order, and the others after them as given. */
export function inRouteOrder<T extends Pick<Workflow, "name">>(workflows: T[]): T[] {
  const rank = (w: T) => { const i = ROUTES.indexOf(w.name); return i < 0 ? ROUTES.length : i; };
  return [...workflows].sort((a, b) => rank(a) - rank(b));
}

/** The setup check's items, in the order the engine gives them. `forge`: the forge's own tool is signed in. */
export const CHECK_ITEMS: CheckItemName[] = ["repository", "copy", "roles", "publication", "forge", "tests", "browser"];
/** The checks a bot makes in the check task; the engine makes the others at once. */
export const BOT_CHECKS: CheckItemName[] = ["tests", "browser"];

/** The Delivery setup as the admin edits it. */
export interface DeliveryDraft {
  repository: string;
  base_branch: string;
  separate_copies: boolean;
  workflows: string[];
  test_command: string;
  test_environment: string;
  qa_guide?: Record<string,string>;
  browser_qa: boolean;
  /** Tasks may ask for no review of a small change, where the writer's own test run stands in for it. */
  allow_no_review: boolean;
  /** Bot ids of the project; "" when no bot is chosen. */
  roles: Record<Role, string>;
  /** Sonata may open draft pull requests. */
  publish: boolean;
  forge: Forge;
  remote: string;
  /** The branch pull requests go into; null follows the start branch. */
  target: string | null;
}

/** A line of the setup check: an item, or a bot's check its task has still to make. */
export type CheckLine = Omit<CheckItem, "result"> & { result: CheckItem["result"] | "running" };

type RoleBot = Pick<BotView, "id" | "handle" | "provider" | "model" | "effort">;

/** The draft of the saved `settings`, or of a new setup. A role whose bot is no longer among `bots` starts unset,
 * so that the admin chooses another. */
export function draftOf(settings: DeliverySettings | null, bots: Pick<BotView, "id">[]): DeliveryDraft {
  const role = (id: string | null | undefined) => (id && bots.some((b) => b.id === id) ? id : "");
  const publication = settings?.publication;
  return {
    repository: settings?.repository ?? "",
    base_branch: settings?.base_branch ?? "",
    separate_copies: settings?.separate_copies ?? true,
    workflows: settings?.workflows ?? [],
    test_command: settings?.test_command ?? "",
    ...(settings?.qa_guide ? {qa_guide:settings.qa_guide} : {}),
    test_environment: settings?.test_environment ?? "",
    browser_qa: settings?.browser_qa ?? false,
    allow_no_review: settings?.allow_no_review ?? false,
    roles: { writer: role(settings?.roles.writer), reviewer: role(settings?.roles.reviewer), qa: role(settings?.roles.qa) },
    publish: publication != null,
    forge: publication?.forge ?? "github",
    remote: publication?.remote ?? "origin",
    target: publication?.target ?? null,
  };
}

/** The Development pack's helper for each role. */
const PACK_HELPERS: Record<Role, string> = { writer: "dev-writer", reviewer: "dev-reviewer", qa: "dev-qa" };

/** `draft` with the Development pack's helpers that are among `bots` chosen for the roles, while no role is chosen
 * yet: a suggestion the form shows selected, which only Save keeps. */
export function withPackHelpers(draft: DeliveryDraft, bots: Pick<BotView, "id" | "handle">[]): DeliveryDraft {
  if (ROLES.some((role) => draft.roles[role] !== "")) return draft;
  const helper = (role: Role) => bots.find((b) => b.handle === PACK_HELPERS[role])?.id ?? "";
  return { ...draft, roles: { writer: helper("writer"), reviewer: helper("reviewer"), qa: helper("qa") } };
}

/** The branch pull requests go into: the one the admin named, else the start branch. */
export const targetOf = (draft: DeliveryDraft) => draft.target ?? draft.base_branch;

/** What Save sends. The engine refuses a workflow that no longer exists, and a deleted workflow has no box to untick,
 * so only the ticked workflows that are still among `workflows` go. */
export function inputOf(draft: DeliveryDraft, workflows: Pick<Workflow, "id">[]): DeliverySettingsInput {
  return {
    repository: draft.repository,
    base_branch: draft.base_branch,
    separate_copies: draft.separate_copies,
    workflows: draft.workflows.filter((id) => workflows.some((w) => w.id === id)),
    test_command: draft.test_command,
    test_environment: draft.test_environment,
    ...(draft.qa_guide ? {qa_guide:draft.qa_guide}:{}),
    browser_qa: draft.browser_qa,
    allow_no_review: draft.allow_no_review,
    roles: { writer: draft.roles.writer || null, reviewer: draft.roles.reviewer || null, qa: draft.roles.qa || null },
    publication: draft.publish ? { forge: draft.forge, remote: draft.remote, target: targetOf(draft) } : null,
  };
}

export const sameProblem = (a: DeliveryProblem, b: DeliveryProblem) =>
  a.code === b.code && JSON.stringify(a.params) === JSON.stringify(b.params);

/** Company rules advise. The admin may save the bots they chose anyway (`delivery.rs` `blocks_save`). */
const COMPANY_WARNINGS = new Set([
  "deliveryRoleVendorUnknown",
  "deliveryReviewerSameVendor",
  "deliveryTesterSameVendor",
  "deliveryRolesBreakWorkflow",
]);
export const companyWarning = (problem: DeliveryProblem) => COMPANY_WARNINGS.has(problem.code);

/** The AI company rule of the chosen bots, as the engine words it (`delivery.rs` `role_rules`): the reviewer and
 * the tester each work for another known company than the writer. A pair is checked only when both of its bots
 * are chosen; the reviewer and the tester may share a company. These are warnings: Save keeps the choice. */
export function roleProblems(roles: Record<Role, string>, bots: RoleBot[]): DeliveryProblem[] {
  const chosen = (id: string) => (id ? bots.find((b) => b.id === id) : undefined);
  const writer = chosen(roles.writer);
  if (!writer) return [];
  const pairs: [Role, string][] = [["reviewer", "deliveryReviewerSameVendor"], ["qa", "deliveryTesterSameVendor"]];
  const out: DeliveryProblem[] = [];
  for (const [role, same] of pairs) {
    const other = chosen(roles[role]);
    const problem = other && pairRule(writer, other, same);
    if (problem && !out.some((p) => sameProblem(p, problem))) out.push(problem);
  }
  return out;
}

function pairRule(writer: RoleBot, other: RoleBot, same: string): DeliveryProblem | null {
  const unknown = (bot: RoleBot) => ({ code: "deliveryRoleVendorUnknown", params: { bot: bot.handle } });
  const mine = vendorOf(writer.provider, writer.model);
  const theirs = vendorOf(other.provider, other.model);
  if (mine === null) return unknown(writer);
  if (theirs === null) return unknown(other);
  return mine === theirs ? { code: same, params: { vendor: vendorName(mine) } } : null;
}

/** The jobs' advice (`roleProblems`) by the job it is shown with: the reviewer's or the tester's pair with the
 * writer under that job, and a bot whose AI company is unknown under the first job it does. */
export function adviceByJob(roles: Record<Role, string>, bots: RoleBot[]): Record<Role, DeliveryProblem[]> {
  const out: Record<Role, DeliveryProblem[]> = { writer: [], reviewer: [], qa: [] };
  const handle = (role: Role) => bots.find((b) => b.id === roles[role])?.handle;
  for (const problem of roleProblems(roles, bots)) {
    const role = problem.code === "deliveryReviewerSameVendor" ? "reviewer"
      : problem.code === "deliveryTesterSameVendor" ? "qa"
      : ROLES.find((r) => handle(r) === problem.params.bot) ?? "writer";
    out[role].push(problem);
  }
  return out;
}

/** A job's bot's coding tool, model and effort as the admin edits them in Delivery setup; model "" is the tool's
 * default, effort "" the CLI's own setting. */
export interface BotEdit {
  provider: Provider;
  model: string;
  effort: string;
}

/** The tool, model and effort the admin sees for `bot`: their edit, else the saved ones. */
export const editOf = (bot: RoleBot, edits: Record<string, BotEdit>): BotEdit =>
  edits[bot.id] ?? { provider: bot.provider, model: bot.model ?? "", effort: bot.effort ?? "" };

const modelOf = (model: string | null) => model?.trim() || null;

/** The bots Save changes, as they are saved: those chosen for a job whose edited tool, model or effort differ from
 * their own. A bot no longer chosen for any job keeps its edit unsaved, until it is chosen again. */
export function changedBots<B extends RoleBot>(bots: B[], roles: Record<Role, string>, edits: Record<string, BotEdit>): B[] {
  return bots.filter((b) => {
    const edit = edits[b.id];
    return edit != null && ROLES.some((role) => roles[role] === b.id)
      && (edit.provider !== b.provider || modelOf(edit.model) !== modelOf(b.model) || (edit.effort || null) !== (b.effort ?? null));
  });
}

/** `bots` with the tool, model and effort Save would give them (`changedBots`). */
export function withBotEdits<B extends RoleBot>(bots: B[], roles: Record<Role, string>, edits: Record<string, BotEdit>): B[] {
  const changed = changedBots(bots, roles, edits);
  return bots.map((b) => {
    if (!changed.includes(b)) return b;
    const { provider, model, effort } = edits[b.id];
    return { ...b, provider, model: modelOf(model), effort: effort || null };
  });
}

/** What `update_bot` gets for `bot` with the admin's `edit`: its name, color, instructions and skills as they are. */
export function botUpdate(bot: Bot, { provider, model, effort }: BotEdit): CreateBotInput {
  return { ...botDraftOf(bot), provider, model: modelOf(model), effort: effort || null };
}

/** The edit `edit` of `bot` with the coding tool `provider`. Model names belong to their tool, so another tool starts
 * at its default model, and the bot's own tool gets the bot's model and effort back: switching back and forth leaves
 * no edit. Another tool keeps the effort if its CLI takes it, else goes back to the CLI's own setting. */
export const withTool = (bot: RoleBot, edit: BotEdit, provider: Provider): BotEdit =>
  provider === bot.provider
    ? { provider, model: bot.model ?? "", effort: bot.effort ?? "" }
    : { provider, model: "", effort: effortFor(provider, edit.effort) };

/** The bot editor's notes that speak of the chat it is opened from, in this screen's words: of the bot's chats. */
const NOTES_HERE: Record<string, string> = {
  "botForm.providerSwitch": "deliverySetup.providerSwitch",
  "botForm.grokNewConversation": "deliverySetup.grokNewConversation",
  "botForm.antigravityNewConversation": "deliverySetup.antigravityNewConversation",
  "botForm.opencodeNewModel": "deliverySetup.opencodeNewModel",
};

/** What the bot editor notes on the same change to `bot`'s tool and model (`editNotes`), as text keys, worded for
 * Delivery setup, which is no chat (`NOTES_HERE`). */
export const editNotesOf = (bot: Bot, edit: BotEdit) =>
  editNotes(bot, { ...botDraftOf(bot), ...edit }).map((key) => NOTES_HERE[key] ?? key);

/** Whether step `s` takes its bot from a job: a step that names its own bot keeps it. */
const takesJob = (s: WorkflowStep) => s.role != null && s.bot_id === "";

/** The names of the steps the bot chosen for `role` does in `workflows`, each once: the pack's routes first, in the
 * pack's order, then the project's other workflows that take their bots from the jobs. */
export function stepsOfJob(role: Role, workflows: Pick<Workflow, "name" | "def">[]): string[] {
  const steps = inRouteOrder(workflows).flatMap((w) => w.def.steps.filter((s) => takesJob(s) && s.role === role));
  return [...new Set(steps.map((s) => s.name.trim()))];
}

/** Who does a step in Delivery setup's steps by workflow: the user, the bot chosen for the step's job (null while
 * none is), or the bot the workflow names (null while it names none of the project's bots). */
export type StepDoer<B> = { kind: "approval" } | { kind: "job"; role: Role; bot: B | null } | { kind: "fixed"; bot: B | null };

/** A step of a workflow that changes code, with who does it and the AI company advice it gets. */
export interface StepLine<B> {
  id: string;
  name: string;
  doer: StepDoer<B>;
  advice: WorkflowProblem[];
}

/** The steps of each of the project's workflows that change code: those that take their bots from the jobs and those
 * `ticked`, the pack's routes first, leaving out a workflow with no steps. A step's bot is the one `roles` chose for its job, as `bots` has it; the advice
 * marks the step `workflowAdvice` names. */
export function stepsByWorkflow<B extends RoleBot>(
  workflows: Pick<Workflow, "id" | "name" | "def">[], ticked: string[], roles: Record<Role, string>, bots: B[],
): { id: string; name: string; steps: StepLine<B>[] }[] {
  const roster = rosterOf(bots);
  const bot = (id: string) => bots.find((b) => b.id === id) ?? null;
  const doer = (s: WorkflowStep): StepDoer<B> => {
    if (isApproval(s)) return { kind: "approval" };
    if (takesJob(s)) return { kind: "job", role: s.role!, bot: bot(roles[s.role!]) };
    return { kind: "fixed", bot: bot(s.bot_id) };
  };
  const changesCode = (w: Pick<Workflow, "id" | "def">) => w.def.steps.length > 0 && (usesRoles(w.def) || ticked.includes(w.id));
  return inRouteOrder(workflows.filter(changesCode)).map((w) => {
    const advice = workflowAdvice(w.def, roster, roles);
    const steps = w.def.steps.map((s) => ({ id: s.id, name: s.name.trim(), doer: doer(s), advice: advice.filter((p) => p.stepId === s.id) }));
    return { id: w.id, name: w.name, steps };
  });
}

/** The lines of the setup check. While its task runs, a bot's check that is not among the items is still to be
 * made, and shows as running. */
export function checkLines(check: SetupCheck): CheckLine[] {
  if (check.status !== "checking") return check.items;
  const running: CheckLine[] = BOT_CHECKS.filter((name) => !check.items.some((item) => item.name === name)).map(
    (name) => ({ name, result: "running", detail: null, problems: [], evidence: [] }),
  );
  const order = (line: CheckLine) => CHECK_ITEMS.indexOf(line.name);
  return [...check.items, ...running].sort((a, b) => order(a) - order(b));
}
