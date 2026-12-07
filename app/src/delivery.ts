import type {
  BotView,
  CheckItem,
  CheckItemName,
  DeliveryProblem,
  DeliveryRole,
  DeliverySettings,
  DeliverySettingsInput,
  Forge,
  SetupCheck,
  Workflow,
} from "./api";
import { vendorName, vendorOf } from "./workflows";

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

type RoleBot = Pick<BotView, "id" | "handle" | "provider" | "model">;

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
