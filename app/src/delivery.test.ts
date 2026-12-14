import { describe, expect, it } from "vitest";
import type { Bot, BotView, CheckItem, DeliverySettings, SetupCheck, Workflow, WorkflowStep } from "./api";
import {
  CHECK_ITEMS, adviceByJob, botUpdate, changedBots, checkLines, companyWarning, draftOf, editNotesOf, editOf, hasRoutes, inputOf,
  inRouteOrder, roleProblems, ROUTES, stepsByWorkflow, stepsOfJob, withBotEdits, withTool, type DeliveryDraft,
} from "./delivery";

type RoleBot = Pick<BotView, "id" | "handle" | "provider" | "model">;
const bot = (id: string, provider: BotView["provider"], model: string | null = null): RoleBot => ({ id, handle: id, provider, model });
const bots = [bot("coder", "claude"), bot("critic", "codex"), bot("tester", "claude"), bot("mystery", "opencode", "llama-3"),
  bot("gateway", "opencode", "openrouter/openai/gpt-5")];
const workflows = [{ id: "build" }, { id: "fix" }];
const settings: DeliverySettings = {
  repository: "/code/shop", base_branch: "main", separate_copies: false, workflows: ["build"], test_command: "npm test",
  test_environment: "Start the database first.", browser_qa: true, roles: { writer: "coder", reviewer: "critic", qa: null },
  publication: { forge: "gitlab", remote: "upstream", target: "release", remote_url: "git@gitlab.com:acme/shop.git",
    repository: "gitlab.com/acme/shop", allowed_at: "2026-12-01T10:00:00Z" },
};
const roles = (writer = "", reviewer = "", qa = ""): DeliveryDraft["roles"] => ({ writer, reviewer, qa });
const item = (name: CheckItem["name"], result: CheckItem["result"] = "passed"): CheckItem =>
  ({ name, result, detail: null, problems: [], evidence: [] });
const check = (status: SetupCheck["status"], items: CheckItem[]): SetupCheck => ({ status, checked_at: "2026-12-05T09:00:00Z", items, task_id: "check-task" });

describe("the Delivery setup draft", () => {
  it("starts a new setup with a copy of the code per task, no bots and no pull requests", () => {
    expect(draftOf(null, bots)).toEqual({
      repository: "", base_branch: "", separate_copies: true, workflows: [], test_command: "", test_environment: "",
      browser_qa: false, allow_no_review: false, roles: roles(), publish: false, forge: "github", remote: "origin", target: null,
    });
  });

  it("reads the saved settings", () => {
    expect(draftOf(settings, bots)).toEqual({
      repository: "/code/shop", base_branch: "main", separate_copies: false, workflows: ["build"], test_command: "npm test",
      test_environment: "Start the database first.", browser_qa: true, allow_no_review: false, roles: roles("coder", "critic"),
      publish: true, forge: "gitlab", remote: "upstream", target: "release",
    });
    expect(draftOf({ ...settings, allow_no_review: true }, bots).allow_no_review).toBe(true);
  });

  it("shows a role whose bot is no longer in the project as unset", () => {
    const draft = draftOf({ ...settings, roles: { writer: "deleted", reviewer: "critic", qa: "gone" } }, bots);
    expect(draft.roles).toEqual(roles("", "critic", ""));
  });
});

describe("what the Delivery setup saves", () => {
  const draft = draftOf(settings, bots);

  it("sends the settings the admin chose, with unset roles as none", () => {
    expect(inputOf({ ...draft, roles: roles("coder", "", "tester") }, workflows)).toEqual({
      repository: "/code/shop", base_branch: "main", separate_copies: false, workflows: ["build"], test_command: "npm test",
      test_environment: "Start the database first.", browser_qa: true, allow_no_review: false,
      roles: { writer: "coder", reviewer: null, qa: "tester" }, publication: { forge: "gitlab", remote: "upstream", target: "release" },
    });
    expect(inputOf({ ...draft, allow_no_review: true }, workflows).allow_no_review).toBe(true);
  });

  it("drops a ticked workflow that no longer exists", () => {
    expect(inputOf({ ...draft, workflows: ["gone", "build", "fix"] }, workflows).workflows).toEqual(["build", "fix"]);
  });

  it("sends no pull request permission unless it is allowed", () => {
    expect(inputOf({ ...draft, publish: false }, workflows).publication).toBeNull();
  });

  it("sends pull requests into the start branch until the admin names another", () => {
    const fresh = { ...draftOf(null, bots), repository: "/code/shop", base_branch: "develop", publish: true };
    expect(inputOf(fresh, workflows).publication).toEqual({ forge: "github", remote: "origin", target: "develop" });
    expect(inputOf({ ...fresh, target: "main" }, workflows).publication).toEqual({ forge: "github", remote: "origin", target: "main" });
  });
});

/** Advice only: the admin saves any bots, and deliveries run with them. */
describe("the AI company advice on the Delivery bots", () => {
  it("gives none when the reviewer and the tester work for another company than the writer", () => {
    expect(roleProblems(roles("coder", "critic", "gateway"), bots)).toEqual([]);
  });

  it("lets the reviewer and the tester share a company", () => {
    expect(roleProblems(roles("critic", "coder", "tester"), bots)).toEqual([]);
  });

  it("names the company a reviewer shares with the writer", () => {
    expect(roleProblems(roles("coder", "tester"), bots)).toEqual([
      { code: "deliveryReviewerSameVendor", params: { vendor: "Anthropic" } },
    ]);
  });

  it("names the company a tester shares with the writer", () => {
    expect(roleProblems(roles("critic", "", "gateway"), bots)).toEqual([
      { code: "deliveryTesterSameVendor", params: { vendor: "OpenAI" } },
    ]);
  });

  it("names each job pair once when one company does every job", () => {
    expect(roleProblems(roles("coder", "tester", "tester"), bots)).toEqual([
      { code: "deliveryReviewerSameVendor", params: { vendor: "Anthropic" } },
      { code: "deliveryTesterSameVendor", params: { vendor: "Anthropic" } },
    ]);
  });

  it("names a bot whose company is unknown, once", () => {
    expect(roleProblems(roles("mystery", "critic", "tester"), bots)).toEqual([
      { code: "deliveryRoleVendorUnknown", params: { bot: "mystery" } },
    ]);
    expect(roleProblems(roles("coder", "mystery"), bots)).toEqual([
      { code: "deliveryRoleVendorUnknown", params: { bot: "mystery" } },
    ]);
  });

  it("checks a pair only when both of its bots are chosen", () => {
    expect(roleProblems(roles("", "coder", "tester"), bots)).toEqual([]);
    expect(roleProblems(roles("mystery"), bots)).toEqual([]);
    expect(roleProblems(roles("coder", "deleted"), bots)).toEqual([]);
  });

  it("treats an unknown or shared company as a warning", () => {
    for (const problem of roleProblems(roles("coder", "mystery", "tester"), bots)) expect(companyWarning(problem)).toBe(true);
    expect(companyWarning({ code: "deliveryRolesBreakWorkflow", params: { workflow: "Critique", step: "Check", other: "Write", vendor: "Anthropic" } })).toBe(true);
    expect(companyWarning({ code: "deliveryRoleMissing", params: { role: "writer" } })).toBe(false);
  });
});

describe("the AI company advice by job", () => {
  it("shows each pair's advice with the reviewer or the tester", () => {
    expect(adviceByJob(roles("coder", "tester", "tester"), bots)).toEqual({
      writer: [],
      reviewer: [{ code: "deliveryReviewerSameVendor", params: { vendor: "Anthropic" } }],
      qa: [{ code: "deliveryTesterSameVendor", params: { vendor: "Anthropic" } }],
    });
  });

  it("shows a bot whose company is unknown with the first job it does", () => {
    const unknown = [{ code: "deliveryRoleVendorUnknown", params: { bot: "mystery" } }];
    expect(adviceByJob(roles("mystery", "critic"), bots)).toEqual({ writer: unknown, reviewer: [], qa: [] });
    expect(adviceByJob(roles("coder", "", "mystery"), bots)).toEqual({ writer: [], reviewer: [], qa: unknown });
  });

  it("gives none while every pair is fine", () => {
    expect(adviceByJob(roles("coder", "critic", "gateway"), bots)).toEqual({ writer: [], reviewer: [], qa: [] });
  });
});

describe("the tool, model and effort of a job's bot, edited in Delivery setup", () => {
  const saved: Bot = { project_id: "shop", id: "critic", handle: "critic", display_name: "Critic", color: "#123456", provider: "codex",
    model: "gpt-5", instructions: "Review the diff.", config_version: 3, skill_ids: ["checklist"], created_at: "t", updated_at: "t" };
  const coder: Bot = { ...saved, id: "coder", handle: "coder", display_name: "Coder", provider: "claude", model: null };
  const team = [coder, saved];

  it("starts from the bot's own, with no model as the tool's default", () => {
    expect(editOf(saved, {})).toEqual({ provider: "codex", model: "gpt-5", effort: "" });
    expect(editOf(coder, {})).toEqual({ provider: "claude", model: "", effort: "" });
    expect(editOf(coder, { coder: { provider: "grok", model: "", effort: "" } })).toEqual({ provider: "grok", model: "", effort: "" });
  });

  it("changes the bots chosen for a job whose tool or trimmed model differ", () => {
    const chosen = roles("coder", "critic");
    expect(changedBots(team, chosen, { critic: { provider: "codex", model: " gpt-5 ", effort: "" }, coder: { provider: "claude", model: "  ", effort: "" } })).toEqual([]);
    expect(changedBots(team, chosen, { critic: { provider: "codex", model: "gpt-5.1", effort: "" } })).toEqual([saved]);
    expect(changedBots(team, chosen, { coder: { provider: "codex", model: "", effort: "" } })).toEqual([coder]);
  });

  it("changes a bot chosen for two jobs once", () => {
    expect(changedBots(team, roles("coder", "critic", "critic"), { critic: { provider: "claude", model: "", effort: "" } })).toEqual([saved]);
  });

  it("keeps the edit of a bot no longer chosen for a job unsaved", () => {
    const edits = { critic: { provider: "claude" as const, model: "", effort: "" } };
    expect(changedBots(team, roles("coder"), edits)).toEqual([]);
    expect(withBotEdits(team, roles("coder"), edits)).toEqual(team);
  });

  it("gives the edited bots their new tool and trimmed model, and leaves the others as they are", () => {
    const edited = withBotEdits(team, roles("coder", "critic"), { critic: { provider: "opencode", model: " openai/gpt-5 ", effort: "" } });
    expect(edited).toEqual([coder, { ...saved, provider: "opencode", model: "openai/gpt-5", effort: null }]);
    expect(edited[0]).toBe(coder);
    expect(withBotEdits(team, roles("coder", "critic"), { critic: { provider: "codex", model: "", effort: "" } })[1].model).toBeNull();
  });

  it("saves the bot's name, color, instructions and skills as they are", () => {
    expect(botUpdate(saved, { provider: "claude", model: " claude-opus-4-5 ", effort: "" })).toEqual({
      display_name: "Critic", color: "#123456", provider: "claude", model: "claude-opus-4-5", effort: null,
      instructions: "Review the diff.", skill_ids: ["checklist"],
    });
    expect(botUpdate(saved, { provider: "codex", model: "", effort: "" }).model).toBeNull();
  });

  it("starts a new tool at its default model, and gives the bot's own tool its model back", () => {
    expect(withTool(saved, editOf(saved, {}), "claude")).toEqual({ provider: "claude", model: "", effort: "" });
    expect(withTool(saved, editOf(saved, {}), "codex")).toEqual({ provider: "codex", model: "gpt-5", effort: "" });
    expect(withTool(coder, editOf(coder, {}), "claude")).toEqual({ provider: "claude", model: "", effort: "" });
    expect(changedBots(team, roles("coder", "critic"), { critic: withTool(saved, editOf(saved, {}), "codex") }), "back and forth leaves no edit").toEqual([]);
  });

  it("saves an effort the bot didn't have, and Default as none", () => {
    const high = { ...saved, effort: "high" };
    expect(editOf(high, {})).toEqual({ provider: "codex", model: "gpt-5", effort: "high" });
    expect(changedBots([high], roles("critic"), { critic: { provider: "codex", model: "gpt-5", effort: "high" } })).toEqual([]);
    expect(changedBots([high], roles("critic"), { critic: { provider: "codex", model: "gpt-5", effort: "" } })).toEqual([high]);
    expect(withBotEdits([saved], roles("critic"), { critic: { provider: "codex", model: "gpt-5", effort: "max" } })[0].effort)
      .toBe("max");
    expect(botUpdate(high, { provider: "codex", model: "gpt-5", effort: "" }).effort).toBeNull();
    expect(botUpdate(saved, { provider: "codex", model: "gpt-5", effort: "low" }).effort).toBe("low");
  });

  it("keeps an effort the new tool takes, puts one it doesn't back to Default, and gives the bot's own tool its effort back", () => {
    const max = { ...saved, effort: "max" };
    const edit = editOf(max, {});
    expect(withTool(max, edit, "claude")).toEqual({ provider: "claude", model: "", effort: "max" });
    expect(withTool(max, edit, "grok")).toEqual({ provider: "grok", model: "", effort: "" });
    expect(withTool(max, edit, "opencode")).toEqual({ provider: "opencode", model: "", effort: "" });
    const onGrok = withTool(max, edit, "grok");
    expect(withTool(max, onGrok, "codex")).toEqual(edit);
    expect(changedBots([max], roles("critic"), { critic: withTool(max, onGrok, "codex") })).toEqual([]);
  });

  it("notes what the bot editor notes on the same change, in this screen's words where they speak of a chat", () => {
    expect(editNotesOf(saved, { provider: "codex", model: "gpt-5", effort: "" })).toEqual([]);
    expect(editNotesOf(saved, { provider: "codex", model: "gpt-5.1", effort: "" })).toEqual(["botForm.appliesNext"]);
    expect(editNotesOf(saved, { provider: "codex", model: "gpt-5", effort: "high" })).toEqual(["botForm.appliesNext"]);
    expect(editNotesOf(saved, { provider: "claude", model: "", effort: "" })).toEqual(["botForm.appliesNext", "deliverySetup.providerSwitch"]);
    const grok = { ...saved, provider: "grok" as const, model: "grok-4" };
    expect(editNotesOf(grok, { provider: "grok", model: "grok-4-fast", effort: "" })).toEqual(["botForm.appliesNext", "deliverySetup.grokNewConversation"]);
    const antigravity = { ...saved, provider: "antigravity" as const, model: "gemini-3.1-pro-high" };
    expect(editNotesOf(antigravity, { provider: "antigravity", model: "gemini-3-flash", effort: "" })).toEqual([
      "botForm.appliesNext", "deliverySetup.antigravityNewConversation"]);
    const opencode = { ...saved, provider: "opencode" as const, model: "opencode-go/kimi-k3" };
    expect(editNotesOf(opencode, { provider: "opencode", model: "opencode-go/glm-5", effort: "" })).toEqual([
      "botForm.appliesNext", "deliverySetup.opencodeNewModel"]);
  });
});

describe("the steps each job does", () => {
  const step = (id: string, name: string, more: Partial<WorkflowStep> = {}): WorkflowStep =>
    ({ id, name, bot_id: "", instructions: "Do it.", arrows: [], pos: null, ...more });
  const flow = (id: string, name: string, steps: WorkflowStep[]): Pick<Workflow, "id" | "name" | "def"> =>
    ({ id, name, def: { version: 2, start: steps[0]?.id ?? null, steps, start_pos: null, done_pos: null } });
  const feature = flow("feature", "Dev: Feature", [step("spec", "Write the spec", { role: "writer" }),
    step("approve", "Approve the spec", { kind: "approval" }), step("change", "Make the change", { role: "writer" }),
    step("review", "Review the change", { role: "reviewer", independent_of: ["change"] }),
    step("check", "Check the requirements", { role: "qa", independent_of: ["change"] })]);
  const quick = flow("quick", "Dev: Quick fix", [step("change", " Make the change ", { role: "writer" }),
    step("review", "Review the change", { role: "reviewer", independent_of: ["change"] })]);
  const hotfix = flow("hotfix", "Hotfix", [step("patch", "Patch it", { role: "writer" }), step("look", "Look it over", { role: "reviewer", bot_id: "critic" })]);
  const chores = flow("chores", "Chores", [step("tidy", "Tidy up", { bot_id: "coder" })]);

  it("names each step once, the pack's routes first in the pack's order, then the other workflows", () => {
    expect(stepsOfJob("writer", [hotfix, feature, quick])).toEqual(["Make the change", "Write the spec", "Patch it"]);
    expect(stepsOfJob("reviewer", [hotfix, feature, quick])).toEqual(["Review the change"]);
    expect(stepsOfJob("qa", [hotfix, feature, quick])).toEqual(["Check the requirements"]);
  });

  it("leaves out a step that names its own bot, and workflows that take no bot from the jobs", () => {
    expect(stepsOfJob("reviewer", [hotfix, chores])).toEqual([]);
    expect(stepsOfJob("writer", [chores])).toEqual([]);
  });

  it("lists the workflows that change code with who does each step and the advice on it", () => {
    const lines = stepsByWorkflow([chores, hotfix, feature, flow("audit", "Audit", [])], ["chores", "audit"], roles("coder", "tester", "critic"), bots);
    expect(lines.map((w) => w.name)).toEqual(["Dev: Feature", "Chores", "Hotfix"]);
    const [dev, tidy, fix] = lines;
    expect(dev.steps.map((s) => [s.name, s.doer, s.advice.map((p) => p.code)])).toEqual([
      ["Write the spec", { kind: "job", role: "writer", bot: bots[0] }, []],
      ["Approve the spec", { kind: "approval" }, []],
      ["Make the change", { kind: "job", role: "writer", bot: bots[0] }, []],
      ["Review the change", { kind: "job", role: "reviewer", bot: bots[2] }, ["workflowSameVendor"]],
      ["Check the requirements", { kind: "job", role: "qa", bot: bots[1] }, []],
    ]);
    expect(tidy.steps.map((s) => s.doer)).toEqual([{ kind: "fixed", bot: bots[0] }]);
    expect(fix.steps.map((s) => s.doer)).toEqual([{ kind: "job", role: "writer", bot: bots[0] }, { kind: "fixed", bot: bots[1] }]);
  });

  it("leaves out a workflow with no steps, ticked or not", () => {
    expect(stepsByWorkflow([flow("audit", "Audit", []), flow("empty", "Dev: Feature", [])], ["audit"], roles("coder"), bots)).toEqual([]);
  });

  it("shows a job with no bot, and a bot the workflow names that is gone, as none", () => {
    const gone = flow("gone", "Gone", [step("old", "Old step", { bot_id: "deleted" })]);
    const [dev, left] = stepsByWorkflow([feature, gone], ["gone"], roles("", "critic"), bots);
    expect(dev.steps[0].doer).toEqual({ kind: "job", role: "writer", bot: null });
    expect(dev.steps[3].advice, "a job with no bot yet waits").toEqual([]);
    expect(left.steps[0].doer).toEqual({ kind: "fixed", bot: null });
  });

  it("marks the step whose bot's company is unknown", () => {
    const [dev] = stepsByWorkflow([feature], [], roles("mystery", "critic", "critic"), bots);
    expect(dev.steps.flatMap((s) => s.advice.map((p) => [s.id, p.code, p.params.bot]))).toEqual([["change", "workflowVendorUnknown", "mystery"]]);
  });
});

describe("the setup check lines", () => {
  it("are the check's items once it is over", () => {
    const items = [item("repository"), item("copy", "failed"), item("roles", "skipped"), item("publication", "skipped"),
      item("tests"), item("browser", "skipped")];
    expect(checkLines(check("problems", items))).toEqual(items);
  });

  it("keep a roles item that only advises on the AI companies as a warning of a passed check", () => {
    const roles = { ...item("roles", "warning"), problems: [{ code: "deliveryReviewerSameVendor", params: { vendor: "Anthropic" } }] };
    const items = [item("repository"), item("copy"), roles, item("publication", "skipped"), item("tests"), item("browser")];
    expect(checkLines(check("passed", items))).toEqual(items);
  });

  it("show the bot's checks as running, in order, while its task runs", () => {
    const engine = [item("repository"), item("copy"), item("roles"), item("publication", "skipped"), item("forge", "skipped")];
    expect(checkLines(check("checking", engine)).map((line) => [line.name, line.result])).toEqual([
      ["repository", "passed"], ["copy", "passed"], ["roles", "passed"], ["publication", "skipped"], ["forge", "skipped"],
      ["tests", "running"], ["browser", "running"],
    ]);
    const testsOnly = [...engine, item("browser", "skipped")];
    expect(checkLines(check("checking", testsOnly)).map((line) => [line.name, line.result])).toEqual([
      ["repository", "passed"], ["copy", "passed"], ["roles", "passed"], ["publication", "skipped"], ["forge", "skipped"],
      ["tests", "running"], ["browser", "skipped"],
    ]);
  });

  it("put the forge's sign-in after where pull requests go, as Delivery setup lists them", () => {
    expect(CHECK_ITEMS).toEqual(["repository", "copy", "roles", "publication", "forge", "tests", "browser"]);
  });
});

describe("the Development pack's routes", () => {
  const named = (...names: string[]) => names.map((name) => ({ name }));
  it("are the four the pack installs, in the pack's order", () => {
    expect(ROUTES).toEqual(["Dev: Quick fix", "Dev: Fix a defect", "Dev: Feature", "Dev: Large feature"]);
  });

  it("are installed with the three earlier routes, so a project that has not updated the pack is not asked to install it", () => {
    expect(hasRoutes(named("Dev: Quick fix", "Dev: Feature", "Dev: Large feature"))).toBe(true);
    expect(hasRoutes(named("Dev: Large feature", "Dev: Feature", "Dev: Fix a defect", "Dev: Quick fix"))).toBe(true);
    expect(hasRoutes(named("Dev: Quick fix", "Dev: Fix a defect", "Dev: Feature"))).toBe(false);
    expect(hasRoutes(named("Dev: Deliver batch", "Dev: Feature"))).toBe(false);
  });

  it("come first in the pack's order, and other workflows after them in the order given", () => {
    const listed = named("Dev: Feature", "Dev: Fix a defect", "Hotfix", "Dev: Large feature", "Dev: Quick fix", "Audit");
    expect(inRouteOrder(listed).map((w) => w.name)).toEqual(
      ["Dev: Quick fix", "Dev: Fix a defect", "Dev: Feature", "Dev: Large feature", "Hotfix", "Audit"]);
    expect(listed.map((w) => w.name)[0], "the list given is left as it was").toBe("Dev: Feature");
  });
});
