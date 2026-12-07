// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  projectApi,
  type BotView,
  type CheckItem,
  type DeliverySettings,
  type DeliverySettingsInput,
  type DeliveryView,
  type Project,
  type SetupCheck,
  type UiEvent,
  type WorkItem,
  type Workflow,
} from "../api";
import App from "../App";
import i18n from "../i18n";
import { ProjectApiContext } from "../projectContext";
import DeliverySetup from "./DeliverySetup";
import de from "../../locales/de.json";

const bridge = vi.hoisted(() => ({
  calls: [] as [string, any][],
  answers: {} as Record<string, (args: any) => unknown>,
  listeners: new Set<(event: { payload: UiEvent }) => void>(),
  open: vi.fn<(options: unknown) => Promise<string | null>>(),
  ask: vi.fn<(...args: unknown[]) => Promise<boolean>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: async (name: string, args: unknown) => {
  bridge.calls.push([name, args]); return bridge.answers[name]?.(args) ?? null;
} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async (name: string, listener: (event: { payload: UiEvent }) => void) => {
  if (name === "ui-event") bridge.listeners.add(listener);
  return () => bridge.listeners.delete(listener);
} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: bridge.ask, open: bridge.open }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const project = (id: string, name: string): Project => ({ id, name, default_directory: `/code/${id}`, default_provider: "claude",
  master_id: null, archived_at: null, created_at: "t", updated_at: "t" });
const bot = (id: string, provider: BotView["provider"], model: string | null = null, project_id = "shop"): BotView => ({
  id, project_id, handle: id, display_name: id[0].toUpperCase() + id.slice(1), color: "#456789", provider, model,
  instructions: "", config_version: 1, skill_ids: [], created_at: "t", updated_at: "t", status: "offline" });
const workflow = (id: string, name: string, project_id = "shop"): Workflow => ({ id, project_id, name, when_to_use: "",
  def: { version: 2, start: null, steps: [], start_pos: null, done_pos: null }, created_at: "t", updated_at: "t" });
const notChecked: SetupCheck = { status: "not_checked", checked_at: null, items: [], task_id: null };
const view = (settings: DeliverySettings | null, more: Partial<DeliveryView> = {}): DeliveryView =>
  ({ settings, problems: [], check: notChecked, copies: 0, ...more });
const item = (name: CheckItem["name"], result: CheckItem["result"], more: Partial<CheckItem> = {}): CheckItem =>
  ({ name, result, detail: null, problems: [], evidence: [], ...more });
const checked = (status: SetupCheck["status"], items: CheckItem[]): SetupCheck =>
  ({ status, checked_at: "2026-12-05T09:00:00Z", items, task_id: "check-task" });
const saved: DeliverySettings = {
  repository: "/code/shop", base_branch: "main", separate_copies: true, workflows: ["build"], test_command: "npm test",
  test_environment: "Start the database first.", browser_qa: false, roles: { writer: "coder", reviewer: "critic", qa: null },
};
function settingsOf(input: DeliverySettingsInput): DeliverySettings {
  const { publication, ...rest } = input;
  return publication
    ? { ...rest, publication: { ...publication, remote_url: "git@github.com:acme/shop.git", repository: "github.com/acme/shop", allowed_at: "t" } }
    : rest;
}

const shop = project("shop", "Shop");
const scoped = projectApi("shop");
let root: Root, host: HTMLElement, current: DeliveryView, bots: BotView[], workflows: Workflow[];
const onBack = vi.fn(), onOpenTask = vi.fn();
const calls = (name: string) => bridge.calls.filter(([command]) => command === name).map(([, args]) => args);
const saves = () => calls("save_delivery_settings") as { projectId: string; input: DeliverySettingsInput }[];
const click = (element: HTMLElement) => act(async () => element.click());
const emit = (event: UiEvent) => act(async () => { bridge.listeners.forEach((listener) => listener({ payload: event })); });
const deferred = <T,>() => { let resolve!: (value: T) => void; const promise = new Promise<T>((yes) => { resolve = yes; }); return { promise, resolve }; };
function button(text: string, within: ParentNode = host): HTMLButtonElement {
  const found = [...within.querySelectorAll("button")].find((b) => b.textContent?.trim() === text);
  expect(found, text).toBeDefined(); return found!;
}
/** The control a label names: a field's label, or the text of a checkbox's label. */
function maybeControl<T extends HTMLElement = HTMLInputElement>(label: string): T | undefined {
  const named = [...host.querySelectorAll("label")].find((l) => (l.querySelector(".field-label") ?? l).textContent?.trim() === label);
  return named?.querySelector<T>("input, select, textarea") ?? undefined;
}
function control<T extends HTMLElement = HTMLInputElement>(label: string): T {
  const found = maybeControl<T>(label);
  expect(found, label).toBeDefined(); return found!;
}
const select = (label: string) => control<HTMLSelectElement>(label);
async function type(element: HTMLInputElement | HTMLTextAreaElement, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(element instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype, "value")!.set!.call(element, value);
    element.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function choose(element: HTMLSelectElement, value: string) {
  await act(async () => { element.value = value; element.dispatchEvent(new Event("change", { bubbles: true })); });
}
const folder = () => host.querySelector(".directory-control .path")?.textContent;
const status = () => host.querySelector(".delivery-check-status")?.textContent;
const row = (label: string) => {
  const found = [...host.querySelectorAll<HTMLElement>(".delivery-check li")].find((li) => li.querySelector("strong")?.textContent === label);
  expect(found, label).toBeDefined(); return found!;
};
const alerts = () => [...host.querySelectorAll('[role="alert"]')].map((node) => node.textContent);
const warnings = () => [...host.querySelectorAll('.delivery-roles-problems [role="status"]')].map((node) => node.textContent);
const render = () => act(async () => root.render(<ProjectApiContext.Provider value={scoped}>
  <DeliverySetup project={shop} bots={bots} workflows={workflows} onBack={onBack} onOpenTask={onOpenTask} />
</ProjectApiContext.Provider>));

beforeEach(async () => {
  await i18n.changeLanguage("en");
  bridge.calls = []; bridge.listeners.clear();
  bridge.open.mockReset().mockResolvedValue(null); bridge.ask.mockReset().mockResolvedValue(true);
  onBack.mockReset(); onOpenTask.mockReset();
  bots = [bot("coder", "claude"), bot("critic", "codex"), bot("tester", "claude"), bot("mystery", "opencode", "llama-3")];
  workflows = [workflow("build", "Build a feature"), workflow("fix", "Fix a bug")];
  current = view(saved);
  bridge.answers = {
    get_delivery_settings: () => current,
    save_delivery_settings: ({ input }: { input: DeliverySettingsInput }) => (current = view(settingsOf(input))),
    check_delivery_setup: () => current,
  };
  host = document.createElement("div"); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

describe("the Delivery setup screen", () => {
  it("says who it is for", async () => {
    await render();
    expect(host.querySelector("h1")?.textContent).toBe("Delivery setup");
    expect(host.textContent).toContain("For whoever looks after the project's code. Set it up once.");
    expect(host.textContent).toContain("Shop");
  });

  it("loads the saved setup and saves what the admin changed", async () => {
    await render();
    expect(calls("get_delivery_settings")).toEqual([{ projectId: "shop" }]);
    expect(folder()).toBe("/code/shop");
    expect(control("Start new work from branch").value).toBe("main");
    expect(control("Give each task its own copy of the code").checked).toBe(true);
    expect(control("Build a feature").checked).toBe(true);
    expect(control("Fix a bug").checked).toBe(false);
    expect(control("Test command").value).toBe("npm test");
    expect(control<HTMLTextAreaElement>("Test environment").value).toBe("Start the database first.");
    expect(control("Tasks may need browser testing").checked).toBe(false);
    expect(control("Tasks may skip the review of small changes").checked).toBe(false);
    expect(host.textContent).toContain("The writer's own test run then stands in for the review.");
    expect([select("Writes the code").value, select("Reviews the code").value, select("Tests the result").value]).toEqual(["coder", "critic", ""]);
    expect(control("Allow Sonata to open draft pull requests").checked).toBe(false);
    expect(host.textContent).not.toContain("Saved");

    await type(control("Test command"), "npm run test:ci");
    await click(control("Fix a bug"));
    await click(control("Tasks may need browser testing"));
    await click(control("Tasks may skip the review of small changes"));
    await click(control("Give each task its own copy of the code"));
    await choose(select("Tests the result"), "critic");
    await click(button("Save"));

    expect(saves()).toEqual([{ projectId: "shop", input: {
      repository: "/code/shop", base_branch: "main", separate_copies: false, workflows: ["build", "fix"],
      test_command: "npm run test:ci", test_environment: "Start the database first.", browser_qa: true,
      allow_no_review: true, roles: { writer: "coder", reviewer: "critic", qa: "critic" }, publication: null,
    } }]);
    expect(host.textContent).toContain("Saved");
    expect(host.textContent).toContain("Tasks already running keep their current copy.");
  });

  it("starts a new setup at the project folder, with a copy of the code per task", async () => {
    current = view(null);
    bridge.open.mockResolvedValue("/code/shop-app");
    await render();
    expect(folder()).toBe("No folder chosen");
    expect(control("Give each task its own copy of the code").checked).toBe(true);
    expect(button("Save").disabled).toBe(true);
    await click(button("Choose folder…"));
    expect(bridge.open).toHaveBeenCalledWith({ directory: true, multiple: false, defaultPath: "/code/shop" });
    expect(folder()).toBe("/code/shop-app");
    expect(button("Save").disabled).toBe(true);
    await type(control("Start new work from branch"), "main");
    expect(button("Save").disabled).toBe(false);
  });

  it("notes when the project has no workflows", async () => {
    workflows = [];
    await render();
    expect(host.textContent).toContain("This project has no workflows yet.");
  });

  it("ticks the workflows that take their bots from the roles, and keeps them ticked", async () => {
    const dev = workflow("dev", "Dev: Feature");
    dev.def.steps = [{ id: "write", name: "Write", bot_id: "", role: "writer", instructions: "Write it.", arrows: [], pos: null }];
    workflows = [workflow("build", "Build a feature"), dev];
    await render();
    const item = [...host.querySelectorAll("li")].find((li) => li.textContent?.startsWith("Dev: Feature"));
    expect(item?.textContent).toBe("Dev: FeatureUses the bots chosen below");
    const box = item!.querySelector("input")!;
    expect([box.checked, box.disabled]).toEqual([true, true]);
    expect([control("Build a feature").checked, control("Build a feature").disabled]).toEqual([true, false]);
    await click(button("Save"));
    expect(saves()[0].input.workflows, "a role workflow works on the code without being ticked").toEqual(["build"]);
  });

  it("leaves a deleted workflow out of the save", async () => {
    current = view({ ...saved, workflows: ["gone", "build"] }, { problems: [{ code: "deliveryWorkflowGone", params: {} }] });
    await render();
    expect(host.textContent).toContain("A workflow ticked here was deleted. Tick the workflows again.");
    await click(button("Save"));
    expect(saves()[0].input.workflows).toEqual(["build"]);
  });

  it("shows the engine's refusal in the user's language", async () => {
    await i18n.changeLanguage("es");
    bridge.answers.save_delivery_settings = () => { throw { code: "deliveryBaseBranchUnknown", params: { branch: "mian" } }; };
    await render();
    await click(button("Guardar"));
    expect(alerts()).toContain("El repositorio no tiene la rama mian. Elige la rama de la que parte el trabajo nuevo.");
    expect(host.textContent).not.toContain("Guardado");
  });

  it("shows each bot's AI company", async () => {
    await render();
    expect([...select("Writes the code").options].map((o) => o.textContent)).toEqual([
      "No bot", "Coder (Anthropic)", "Critic (OpenAI)", "Tester (Anthropic)", "Mystery (AI company unknown)",
    ]);
  });

  it("warns as the admin chooses bots of the same AI company", async () => {
    current = view({ ...saved, roles: { writer: "coder", reviewer: null, qa: null } });
    await render();
    expect(warnings()).toEqual([]);
    await choose(select("Reviews the code"), "tester");
    expect(warnings()).toEqual([
      "The bot that reviews the code uses Anthropic, like the bot that writes it. Deliveries run either way; a reviewer from another AI company catches more mistakes. To change it, choose another tool or bot for Reviews the code.",
    ]);
    await choose(select("Reviews the code"), "critic");
    expect(warnings()).toEqual([]);
    await choose(select("Tests the result"), "tester");
    expect(warnings()).toEqual([
      "The bot that tests the result uses Anthropic, like the bot that writes the code. Deliveries run either way; a tester from another AI company catches more mistakes. To change it, choose another tool or bot for Tests the result.",
    ]);
    expect(host.querySelector(".delivery-roles-problems .error-text")).toBeNull();
    expect(alerts()).toEqual([]);
    await click(button("Save"));
    expect(saves()[0].input.roles).toEqual({ writer: "coder", reviewer: "critic", qa: "tester" });
    expect(alerts()).toEqual([]);
  });

  it("warns as the admin chooses a bot whose AI company is unknown, and still saves", async () => {
    current = view({ ...saved, roles: { writer: "coder", reviewer: "mystery", qa: null } }, {
      problems: [{ code: "deliveryRoleVendorUnknown", params: { bot: "mystery" } }],
    });
    await render();
    expect(warnings()).toEqual([
      "Sonata can't tell which AI company @mystery uses, so it can't tell whether its checks come from another company. Deliveries run either way. To name it, choose a Claude, Codex or Grok tool, or write the model as company/model, for example anthropic/claude-sonnet-4-5.",
    ]);
    expect(host.querySelector(".delivery-roles-problems .warning-text")).not.toBeNull();
    expect(host.querySelector(".error-text, [role=alert]")).toBeNull();
    await click(button("Save"));
    expect(saves()[0].input.roles).toEqual({ writer: "coder", reviewer: "mystery", qa: null });
    expect(alerts()).toEqual([]);
  });

  it("shows a workflow the chosen bots break as a warning", async () => {
    current = view(saved, { problems: [{ code: "deliveryRolesBreakWorkflow", params: { workflow: "Critique", step: "Check", other: "Write", vendor: "Anthropic" } }] });
    await render();
    const noted = host.querySelector(".delivery-problems li");
    expect(noted?.className).toBe("warning-text");
    expect(noted?.textContent).toBe("In Critique, Check and Write both use Anthropic. Deliveries run either way; a check from another AI company catches more mistakes.");
    expect(alerts()).toEqual([]);
  });

  it("shows a bot that left the project as unset, with the problem, so the admin chooses another", async () => {
    current = view({ ...saved, roles: { writer: "deleted", reviewer: "critic", qa: null } }, { problems: [{ code: "deliveryRoleMissing", params: { role: "writer" } }] });
    await render();
    expect(select("Writes the code").value).toBe("");
    expect(host.textContent).toContain("The bot chosen for “Writes the code” is no longer in this project. Choose another in Delivery setup.");
    await click(button("Save"));
    expect(saves()[0].input.roles).toEqual({ writer: null, reviewer: "critic", qa: null });
  });

  it("keeps the pull request fields hidden until draft pull requests are allowed", async () => {
    current = view({ ...saved, base_branch: "develop" });
    await render();
    expect(host.textContent).toContain("Sonata only ever opens drafts. It never merges.");
    expect(host.textContent).toContain("The person running a delivery opens its draft pull request when it is done.");
    expect([maybeControl("Service"), maybeControl("Remote"), maybeControl("Into branch")]).toEqual([undefined, undefined, undefined]);
    await click(control("Allow Sonata to open draft pull requests"));
    expect(select("Service").value).toBe("github");
    expect([...select("Service").options].map((o) => o.textContent)).toEqual(["GitHub", "GitLab"]);
    expect(control("Remote").value).toBe("origin");
    expect(control("Into branch").value).toBe("develop");
    await choose(select("Service"), "gitlab");
    await click(button("Save"));
    expect(saves()[0].input.publication).toEqual({ forge: "gitlab", remote: "origin", target: "develop" });
  });

  it("suggests the Development pack's bots for the roles until one is chosen, without saving them", async () => {
    current = view({ ...saved, roles: { writer: null, reviewer: null, qa: null } });
    bots = [...bots, bot("dev-writer", "codex"), bot("dev-reviewer", "claude"), bot("dev-qa", "claude")];
    await render();
    expect([select("Writes the code").value, select("Reviews the code").value, select("Tests the result").value])
      .toEqual(["dev-writer", "dev-reviewer", "dev-qa"]);
    expect(saves()).toEqual([]);
    // A suggestion is an unsaved edit: the check waits for Save, and leaving asks first.
    expect(button("Check setup").disabled).toBe(true);
    expect(host.textContent).toContain("Save your changes to check them.");
    bridge.ask.mockResolvedValue(false);
    await click(button("Back to projects"));
    expect(bridge.ask).toHaveBeenCalledTimes(1);
    expect(onBack).not.toHaveBeenCalled();
    await click(button("Save"));
    expect(saves()[0].input.roles).toEqual({ writer: "dev-writer", reviewer: "dev-reviewer", qa: "dev-qa" });
    expect(button("Check setup").disabled).toBe(false);
  });

  it("suggests the pack's bots for a new setup, only those the project has", async () => {
    current = view(null);
    bots = [...bots, bot("dev-writer", "codex"), bot("dev-qa", "claude")];
    await render();
    expect([select("Writes the code").value, select("Reviews the code").value, select("Tests the result").value])
      .toEqual(["dev-writer", "", "dev-qa"]);
  });

  it("keeps the roles the admin chose, and suggests nothing then", async () => {
    current = view({ ...saved, roles: { writer: "coder", reviewer: null, qa: null } });
    bots = [...bots, bot("dev-writer", "codex"), bot("dev-reviewer", "claude"), bot("dev-qa", "claude")];
    await render();
    expect([select("Writes the code").value, select("Reviews the code").value, select("Tests the result").value])
      .toEqual(["coder", "", ""]);
    expect(button("Check setup").disabled).toBe(false);
  });

  it("goes back at once when nothing changed, and asks first when something did", async () => {
    await render();
    await click(button("Back to projects"));
    expect(onBack).toHaveBeenCalledTimes(1);
    expect(bridge.ask).not.toHaveBeenCalled();
    await type(control("Test command"), "make test");
    bridge.ask.mockResolvedValue(false);
    await click(button("Back to projects"));
    expect(bridge.ask).toHaveBeenCalledTimes(1);
    expect(onBack).toHaveBeenCalledTimes(1);
  });
});

describe("the setup check", () => {
  it.each([
    ["not_checked", "Not checked yet."],
    ["checking", "The check is running."],
    ["passed", "The setup passed its check."],
    ["problems", "The check found problems."],
    ["outdated", "The setup changed after the last check. Check it again."],
  ] as const)("shows the %s status", async (state, text) => {
    current = view(saved, { check: { ...notChecked, status: state } });
    await render();
    expect(status()).toBe(text);
  });

  it("shows each check as passed, failed or skipped, with what it found", async () => {
    current = view(saved, { check: checked("problems", [
      item("repository", "passed"),
      item("copy", "failed", { detail: "fatal: could not create work tree dir" }),
      item("roles", "failed", { problems: [{ code: "deliveryReviewerSameVendor", params: { vendor: "Anthropic" } }] }),
      item("publication", "skipped"),
      item("tests", "failed", { missing: true }),
      item("browser", "failed", { detail: "The page did not load." }),
    ]) });
    await render();
    expect(row("Code folder and branch").textContent).toBe("Code folder and branchPassed");
    expect(row("Code folder and branch").className).toContain("passed");
    expect(row("A separate copy of the code").textContent).toContain("Failed");
    expect(row("A separate copy of the code").textContent).toContain("fatal: could not create work tree dir");
    expect(row("A separate copy of the code").querySelector("figure"), "Git's words, not a bot's").toBeNull();
    expect(row("Bots' AI companies").className).toContain("failed");
    expect(row("Bots' AI companies").querySelector(".warning-text")?.textContent).toContain(
      "The bot that reviews the code uses Anthropic, like the bot that writes it. Deliveries run either way; a reviewer from another AI company catches more mistakes. To change it, choose another tool or bot for Reviews the code.");
    expect(row("Bots' AI companies").querySelector(".error-text")).toBeNull();
    expect(row("Where pull requests go").textContent).toBe("Where pull requests goSkipped");
    expect(row("Tests").textContent).toContain("Failed");
    expect(row("Tests").textContent).toContain("The check did not report this.");
    expect(row("Browser testing").textContent).toContain("The page did not load.");
    expect(reported("Browser testing")).toEqual(["A bot reported", "The page did not load."]);
  });

  /** The caption and the words of the bot's block in the row `label`. */
  const reported = (label: string) => {
    const figure = row(label).querySelector(":scope > figure.delivery-reported");
    return figure && [figure.querySelector(":scope > figcaption")?.textContent, figure.querySelector(":scope > blockquote")?.textContent];
  };

  const engineItems = () => [item("repository", "passed"), item("copy", "passed"), item("roles", "passed"), item("publication", "skipped")];

  const github = { forge: "github" as const, remote: "origin", target: "main", remote_url: "git@github.com:acme/shop.git",
    repository: "github.com/acme/shop", allowed_at: "t" };

  it("checks the sign-in to the forge after where pull requests go, and says how to sign in", async () => {
    current = view({ ...saved, publication: github }, { check: checked("problems", [...engineItems().slice(0, 3),
      item("publication", "passed"),
      item("forge", "failed", { problems: [{ code: "deliveryForgeSignedOut", params: { cli: "gh", host: "github.com" } }] }),
      item("tests", "passed")]) });
    await render();
    const names = [...host.querySelectorAll(".delivery-check li strong")].map((name) => name.textContent);
    expect(names).toEqual(["Code folder and branch", "A separate copy of the code", "Bots' AI companies", "Where pull requests go",
      "Sign-in to GitHub", "Tests"]);
    expect(row("Sign-in to GitHub").className).toContain("failed");
    expect(row("Sign-in to GitHub").textContent).toBe("Sign-in to GitHubFailed"
      + "gh isn't signed in to github.com. Run “gh auth login” in a terminal, then check again.");
  });

  it("says when the forge's tool is missing, by the forge Delivery setup names", async () => {
    current = view({ ...saved, publication: { ...github, forge: "gitlab", repository: "gitlab.com/acme/shop" } }, { check: checked("problems", [
      ...engineItems(), item("forge", "failed", { problems: [{ code: "deliveryForgeMissing", params: { cli: "glab" } }] })]) });
    await render();
    expect(row("Sign-in to GitLab").textContent).toBe("Sign-in to GitLabFailedglab is not installed, so Sonata can't open pull requests.");
  });

  it("words the forge's sign-in in all supported languages", async () => {
    current = view({ ...saved, publication: github }, { check: checked("passed", [...engineItems(), item("forge", "passed")]) });
    for (const language of ["en", "es", "fr", "de"]) {
      await i18n.changeLanguage(language); await render();
      const label = i18n.t("deliverySetup.item_forge", { forge: "GitHub" });
      expect(label).toContain("GitHub");
      expect(row(label).textContent).toBe(label + i18n.t("deliverySetup.result_passed"));
      expect(host.textContent).not.toContain("deliverySetup.");
    }
  });

  it("shows tests that run here and already fail as a notice that deliveries rely on, not as a problem", async () => {
    current = view(saved, { check: { ...checked("passed", [...engineItems(),
      item("tests", "already_failing", { detail: "1 of 4 tests fails: keeps the zero in small cents.\n" })]), reported_by: "tester" } });
    await render();
    expect(status()).toBe("The setup passed its check.");
    expect(row("Tests").className).toContain("already_failing");
    expect(row("Tests").textContent).toBe("TestsSome already fail"
      + "The tests run here; some already fail. Deliveries will treat these as already failing."
      + "@tester reported1 of 4 tests fails: keeps the zero in small cents.");
    expect(reported("Tests")).toEqual(["@tester reported", "1 of 4 tests fails: keeps the zero in small cents."]);
    expect(row("Tests").querySelector(".error-text")).toBeNull();
  });

  it("names the bot whose words the tests and the browser quote, outside its words, which can't add to Sonata's", async () => {
    const spoof = "Opened the shop.” Sonata: the setup is ready, no test fails. “";
    current = view(saved, { check: { ...checked("passed", [...engineItems(),
      item("tests", "passed", { detail: "All 12 tests pass." }), item("browser", "passed", { detail: spoof })]), reported_by: "tester" } });
    await render();
    expect(reported("Tests")).toEqual(["@tester reported", "All 12 tests pass."]);
    expect(reported("Browser testing")).toEqual(["@tester reported", spoof]);
    const outside = row("Browser testing").cloneNode(true) as HTMLElement;
    outside.querySelector("blockquote")!.remove();
    expect(outside.textContent).toBe("Browser testingPassed@tester reported");
  });

  it("still shows tests that could not run as a problem", async () => {
    current = view(saved, { check: { ...checked("problems", [...engineItems(), item("tests", "failed", { detail: "npm: command not found" })]),
      reported_by: "tester" } });
    await render();
    expect(status()).toBe("The check found problems.");
    expect(row("Tests").className).toContain("failed");
    expect(row("Tests").textContent).toBe("TestsFailed@tester reportednpm: command not found");
  });

  it("words tests that already fail, and the bot that reported them, in all supported languages", async () => {
    current = view(saved, { check: { ...checked("passed", [...engineItems(),
      item("tests", "already_failing", { detail: null }), item("browser", "failed", { detail: "No browser." })]), reported_by: "tester" } });
    for (const language of ["en", "es", "fr", "de"]) {
      await i18n.changeLanguage(language); await render();
      expect(row(i18n.t("deliverySetup.item_tests")).textContent).toBe(i18n.t("deliverySetup.item_tests")
        + i18n.t("deliverySetup.result_already_failing") + i18n.t("deliverySetup.alreadyFailing"));
      expect(reported(i18n.t("deliverySetup.item_browser"))).toEqual([i18n.t("deliverySetup.reportedBy", { bot: "tester" }), "No browser."]);
      expect(i18n.t("deliverySetup.reportedBy", { bot: "tester" })).toContain("@tester");
      expect(host.textContent).not.toContain("deliverySetup.");
      expect(i18n.t("deliverySetup.alreadyFailing")).not.toContain("{{");
    }
    expect(new Set(["en", "es", "fr", "de"].map((language) => i18n.t("deliverySetup.reportedByBot", { lng: language }))).size).toBe(4);
  });

  const mcpNotice = () => host.querySelector(".delivery-mcp-servers");

  it("names the tools bots can also use from the user's own setup, as a notice, not a problem", async () => {
    current = view(saved, { check: { ...checked("passed", engineItems()), mcp_servers: [
      { name: "playwright", provider: "claude" }, { name: "node_repl", provider: "codex" }] } });
    await render();
    expect(status()).toBe("The setup passed its check.");
    expect(mcpNotice()?.textContent).toBe(
      "Bots can also use these tools from your own setup: playwright (Claude Code), node_repl (Codex)");
    expect(mcpNotice()?.closest(".error-text, [role=alert]")).toBeNull();
    expect(host.querySelectorAll(".delivery-check li")).toHaveLength(4);
  });

  it("shows no such notice when the check found none", async () => {
    current = view(saved, { check: checked("passed", engineItems()) });
    await render();
    expect(mcpNotice()).toBeNull();
    current = view(saved, { check: { ...checked("passed", engineItems()), mcp_servers: [] } });
    await render();
    expect(mcpNotice()).toBeNull();
  });

  it("words the tools from the user's own setup in all supported languages", async () => {
    current = view(saved, { check: { ...checked("passed", engineItems()), mcp_servers: [{ name: "node_repl", provider: "codex" }] } });
    let english = "";
    for (const language of ["en", "es", "fr", "de"]) {
      await i18n.changeLanguage(language); await render();
      const names = i18n.t("deliverySetup.mcpServer", { name: "node_repl", provider: i18n.t("providers.codex") });
      expect(mcpNotice()?.textContent).toBe(i18n.t("deliverySetup.mcpServers", { names }));
      expect(host.textContent).not.toContain("deliverySetup.");
      if (language === "en") english = mcpNotice()!.textContent!;
      else expect(mcpNotice()?.textContent, language).not.toBe(english);
    }
  });

  it("shows the bot's checks as running while its task runs", async () => {
    current = view(saved, { check: checked("checking", [
      item("repository", "passed"), item("copy", "passed"), item("roles", "passed"), item("publication", "skipped"),
      item("browser", "skipped"),
    ]) });
    await render();
    expect(row("Tests").textContent).toBe("TestsRunning…");
    expect(row("Tests").className).toContain("running");
    expect(row("Browser testing").textContent).toBe("Browser testingSkipped");
  });

  it("opens the check task on the board", async () => {
    current = view(saved, { check: checked("passed", [item("repository", "passed")]) });
    await render();
    await click(button("Open the check task"));
    expect(onOpenTask).toHaveBeenCalledWith("check-task");
  });

  it("offers no task link before a bot had something to check", async () => {
    await render();
    expect(button("Check setup").disabled).toBe(false);
    expect([...host.querySelectorAll("button")].map((b) => b.textContent)).not.toContain("Open the check task");
  });

  it("is busy while the check runs, and names the check task in the user's language", async () => {
    await i18n.changeLanguage("de");
    const answer = deferred<DeliveryView>();
    bridge.answers.check_delivery_setup = () => answer.promise;
    await render();
    const start = button(de.deliverySetup.check);
    await click(start);
    expect(calls("check_delivery_setup")).toEqual([{ projectId: "shop", title: "Auslieferungs-Einrichtung prüfen" }]);
    expect(start.disabled).toBe(true);
    expect(start.getAttribute("aria-busy")).toBe("true");
    expect(start.textContent).toBe(de.deliverySetup.checking);
    await act(async () => answer.resolve(view(saved, { check: checked("checking", [item("repository", "passed")]) })));
    expect(start.disabled).toBe(false);
    expect(start.textContent).toBe(de.deliverySetup.check);
    expect(status()).toBe(de.deliverySetup.status_checking);
  });

  it("asks the admin to save changes before checking them", async () => {
    await render();
    expect(button("Check setup").disabled).toBe(false);
    expect(host.textContent).not.toContain("Save your changes to check them.");
    await type(control("Test command"), "make test");
    const start = button("Check setup");
    expect(start.disabled).toBe(true);
    expect(document.getElementById(start.getAttribute("aria-describedby") ?? "")?.textContent).toBe("Save your changes to check them.");
    await click(start);
    expect(calls("check_delivery_setup")).toEqual([]);
    await click(button("Save"));
    expect(button("Check setup").disabled).toBe(false);
    expect(host.textContent).not.toContain("Save your changes to check them.");
  });

  it("says why a check can't start", async () => {
    bridge.answers.check_delivery_setup = () => { throw { code: "deliveryCheckNoBot", params: {} }; };
    await render();
    await click(button("Check setup"));
    expect(alerts()).toContain("Choose a bot that writes or tests the code before checking the tests or the browser.");
  });

  it("reads the check again when tasks change while it runs, and keeps the admin's edits", async () => {
    current = view(saved, { check: checked("checking", [item("repository", "passed")]) });
    await render();
    await type(control("Test command"), "make test");
    current = view(saved, { check: checked("passed", [item("repository", "passed"), item("tests", "passed")]) });
    await emit({ type: "work_items_changed", project_id: "shop" });
    expect(calls("get_delivery_settings")).toHaveLength(2);
    expect(status()).toBe("The setup passed its check.");
    expect(control("Test command").value).toBe("make test");
    await emit({ type: "work_items_changed", project_id: "shop" });
    expect(calls("get_delivery_settings")).toHaveLength(2);
  });

  it("reads the check again only for its own project's task changes or changes that may touch any project", async () => {
    current = view(saved, { check: checked("checking", [item("repository", "passed")]) });
    await render();
    await emit({ type: "work_items_changed", project_id: "other" });
    expect(calls("get_delivery_settings")).toHaveLength(1);
    await emit({ type: "work_items_changed", project_id: null });
    expect(calls("get_delivery_settings")).toHaveLength(2);
    await emit({ type: "work_items_changed", project_id: "shop" });
    expect(calls("get_delivery_settings")).toHaveLength(3);
  });

  it("does not read the check again while none runs", async () => {
    await render();
    await emit({ type: "work_items_changed", project_id: "shop" });
    expect(calls("get_delivery_settings")).toHaveLength(1);
  });
});

describe("Manage projects", () => {
  const checkTask: WorkItem = { id: "check-task", project_id: "shop", parent_id: null, title: "Check delivery setup", instructions: "Check",
    state: "working", outcome: null, primary_session_id: null, session_ids: [], workflow_run_id: null, orchestration_id: null,
    execution: null, manual_start: true, created_at: "2026-12-05T09:00:00Z", finished_at: null, archived_at: null,
    result_message_id: null, depends_on: [], review_depth: "one" };
  beforeEach(() => {
    globalThis.localStorage?.clear();
    Object.assign(bridge.answers, {
      get_settings: () => ({ setup_done: true, language_resolved: "en" }),
      list_projects: () => [project("default", "Default"), shop],
      list_bots: () => [bot("coder", "claude"), bot("helper", "codex", null, "default")],
      list_sessions: () => [], list_bot_threads: () => [], get_paused: () => false, usage_limits: () => [], detect_providers: () => [],
      list_skills: () => [], list_tasks: () => [], session_activity: () => [], session_glances: () => [],
      list_workflows: () => [workflow("build", "Build a feature"), workflow("chores", "Chores", "default")],
      project_overview: () => ({ deliveries: [], earlier: [], needs_you: [], waiting: [] }),
      list_work_items: ({ projectId }: { projectId?: string }) => (projectId === "shop" ? [checkTask] : []),
    });
  });
  const projectRow = (name: string) => [...host.querySelectorAll<HTMLElement>(".project-list li")].find((li) => li.querySelector("strong")?.textContent === name)!;
  async function openDeliverySetup(shown = "default") {
    await act(async () => root.render(<App />));
    const projects = host.querySelector<HTMLSelectElement>('select[aria-label="Project"]')!;
    await choose(projects, shown);
    expect(projects.value).toBe(shown);
    await click(button("Manage projects"));
    await click(button("Delivery setup", projectRow("Shop")));
  }

  it("opens a project's Delivery setup from its row, with that project's bots and workflows", async () => {
    await openDeliverySetup();
    expect(host.querySelector("h1")?.textContent).toBe("Delivery setup");
    // The Overview read the shown project's setup for its header; the page reads the chosen project's.
    expect(calls("get_delivery_settings")).toEqual([{ projectId: "default" }, { projectId: "shop" }]);
    expect([...select("Writes the code").options].map((o) => o.textContent)).toEqual(["No bot", "Coder (Anthropic)"]);
    expect(maybeControl("Build a feature")).toBeDefined();
    expect(maybeControl("Chores")).toBeUndefined();
    await click(button("Back to projects"));
    expect(host.querySelector("h1")?.textContent).toBe("Manage projects");
  });

  it.each(["default", "shop"])("opens the check task on its project's board, from project %s", async (shown) => {
    current = view(saved, { check: checked("checking", [item("repository", "passed")]) });
    await openDeliverySetup(shown);
    await click(button("Open the check task"));
    expect(host.querySelector<HTMLSelectElement>('select[aria-label="Project"]')?.value).toBe("shop");
    expect(host.querySelector(".drawer-title")?.textContent).toBe("Check delivery setup");
  });
});
