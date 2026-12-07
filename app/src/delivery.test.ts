import { describe, expect, it } from "vitest";
import type { BotView, CheckItem, DeliverySettings, SetupCheck } from "./api";
import { CHECK_ITEMS, checkLines, companyWarning, draftOf, hasRoutes, inputOf, inRouteOrder, roleProblems, ROUTES, type DeliveryDraft } from "./delivery";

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
