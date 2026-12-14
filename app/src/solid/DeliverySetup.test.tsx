import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  projectApi,
  type Bot,
  type BotView,
  type CheckItem,
  type DeliverySettings,
  type DeliverySettingsInput,
  type DeliveryView,
  type Project,
  type ProviderStatus,
  type SetupCheck,
  type UiEvent,
  type WorkItem,
  type Workflow,
  type WorkflowStep,
} from "../api";
import App from "./App";
import i18n from "./i18n";
import { ProjectContext } from "./context";
import { createProjectStore } from "./stores";
import DeliverySetup from "./DeliverySetup";
import { EFFORT_SETTLE_MS } from "./useEffortLevels";
import de from "../../locales/de.json";

const bridge = vi.hoisted(() => ({
  calls: [] as [string, any][],
  answers: {} as Record<string, (args: any) => unknown>,
  listeners: new Set<(event: { payload: UiEvent }) => void>(),
  open: vi.fn<(options: unknown) => Promise<string | null>>(),
  ask: vi.fn<(...args: unknown[]) => Promise<boolean>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (name: string, args: unknown) => {
    bridge.calls.push([name, args]);
    return bridge.answers[name]?.(args) ?? null;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, listener: (event: { payload: UiEvent }) => void) => {
    if (name === "ui-event") bridge.listeners.add(listener);
    return () => bridge.listeners.delete(listener);
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: bridge.ask, open: bridge.open }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));

const project = (id: string, name: string): Project => ({
  id,
  name,
  default_directory: `/code/${id}`,
  default_provider: "claude",
  master_id: null,
  archived_at: null,
  created_at: "t",
  updated_at: "t",
});
const bot = (id: string, provider: BotView["provider"], model: string | null = null, project_id = "shop"): BotView => ({
  id,
  project_id,
  handle: id,
  display_name: id[0].toUpperCase() + id.slice(1),
  color: "#456789",
  provider,
  model,
  instructions: "",
  config_version: 1,
  skill_ids: [],
  created_at: "t",
  updated_at: "t",
  status: "offline",
});
const workflow = (id: string, name: string, project_id = "shop"): Workflow => ({
  id,
  project_id,
  name,
  when_to_use: "",
  def: { version: 2, start: null, steps: [], start_pos: null, done_pos: null },
  created_at: "t",
  updated_at: "t",
});
const step = (id: string, name: string, more: Partial<WorkflowStep> = {}): WorkflowStep => ({
  id,
  name,
  bot_id: "",
  instructions: "Do it.",
  arrows: [],
  pos: null,
  ...more,
});
const route = (id: string, name: string, steps: WorkflowStep[]): Workflow => {
  const w = workflow(id, name);
  return { ...w, def: { ...w.def, steps } };
};
/** The Development pack's routes, out of the pack's order, with their steps' jobs as the pack has them (`routes.json`). */
const devRoutes = () => [
  route("feature", "Dev: Feature", [
    step("spec", "Write the spec", { role: "writer" }),
    step("spec_review", "Review the spec", { role: "reviewer", independent_of: ["spec"] }),
    step("approve", "Approve the spec", { kind: "approval" }),
    step("change", "Make the change", { role: "writer" }),
    step("review", "Review the change", { role: "reviewer", independent_of: ["change"] }),
    step("check", "Check the requirements", { role: "qa", independent_of: ["change"] }),
  ]),
  route("large", "Dev: Large feature", [
    step("spec", "Write the spec", { role: "writer" }),
    step("spec_review", "Review the spec", { role: "reviewer", independent_of: ["spec"] }),
    step("approve", "Approve the spec", { kind: "approval" }),
    step("plan", "Plan the parts", { role: "writer" }),
    step("check", "Check the requirements", { role: "qa", independent_of: ["plan"] }),
  ]),
  route("quick", "Dev: Quick fix", [
    step("change", "Make the change", { role: "writer" }),
    step("review", "Review the change", { role: "reviewer", independent_of: ["change"] }),
  ]),
  route("defect", "Dev: Fix a defect", [
    step("reproduce", "Reproduce the defect", { role: "writer" }),
    step("confirm", "Check the reproduction", { role: "reviewer", independent_of: ["reproduce"] }),
    step("fix", "Fix the defect", { role: "writer" }),
    step("review", "Review the fix", { role: "reviewer", independent_of: ["fix"] }),
  ]),
];
const notChecked: SetupCheck = { status: "not_checked", checked_at: null, items: [], task_id: null };
const view = (settings: DeliverySettings | null, more: Partial<DeliveryView> = {}): DeliveryView => ({
  settings,
  problems: [],
  check: notChecked,
  copies: 0,
  ...more,
});
const item = (name: CheckItem["name"], result: CheckItem["result"], more: Partial<CheckItem> = {}): CheckItem => ({
  name,
  result,
  detail: null,
  problems: [],
  evidence: [],
  ...more,
});
const checked = (status: SetupCheck["status"], items: CheckItem[]): SetupCheck => ({
  status,
  checked_at: "2026-12-05T09:00:00Z",
  items,
  task_id: "check-task",
});
const saved: DeliverySettings = {
  repository: "/code/shop",
  base_branch: "main",
  separate_copies: true,
  workflows: ["build"],
  test_command: "npm test",
  test_environment: "Start the database first.",
  browser_qa: false,
  roles: { writer: "coder", reviewer: "critic", qa: null },
};
function settingsOf(input: DeliverySettingsInput): DeliverySettings {
  const { publication, ...rest } = input;
  return publication
    ? {
        ...rest,
        publication: {
          ...publication,
          remote_url: "git@github.com:acme/shop.git",
          repository: "github.com/acme/shop",
          allowed_at: "t",
        },
      }
    : rest;
}

const shop = project("shop", "Shop");
const scoped = projectApi("shop");
let dispose: () => void, host: HTMLElement, current: DeliveryView, bots: BotView[], workflows: Workflow[];
let providers: ProviderStatus[] | null, chatting: string[];
const onBack = vi.fn(),
  onOpenTask = vi.fn(),
  onBotSaved = vi.fn<(bot: Bot) => void>();
const calls = (name: string) => bridge.calls.filter(([command]) => command === name).map(([, args]) => args);
const saves = () => calls("save_delivery_settings") as { projectId: string; input: DeliverySettingsInput }[];
const botSaves = () => calls("update_bot") as { projectId: string; botId: string; input: Record<string, unknown> }[];
const click = (element: HTMLElement) => interact(async () => element.click());
const emit = (event: UiEvent) =>
  interact(async () => {
    bridge.listeners.forEach((listener) => listener({ payload: event }));
  });
const deferred = <T,>() => {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((yes) => {
    resolve = yes;
  });
  return { promise, resolve };
};
function button(text: string, within: ParentNode = host): HTMLButtonElement {
  const found = [...within.querySelectorAll("button")].find((b) => b.textContent?.trim() === text);
  expect(found, text).toBeDefined();
  return found!;
}
/** The control a label names: a field's label, or the text of a checkbox's label. */
function maybeControl<T extends HTMLElement = HTMLInputElement>(label: string): T | undefined {
  const named = [...host.querySelectorAll("label")].find(
    (l) => (l.querySelector(".field-label") ?? l).textContent?.trim() === label,
  );
  return named?.querySelector<T>("input, select, textarea") ?? undefined;
}
function control<T extends HTMLElement = HTMLInputElement>(label: string): T {
  const found = maybeControl<T>(label);
  expect(found, label).toBeDefined();
  return found!;
}
const select = (label: string) => control<HTMLSelectElement>(label);
async function type(element: HTMLInputElement | HTMLTextAreaElement, value: string) {
  await interact(async () => {
    Object.getOwnPropertyDescriptor(
      element instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype,
      "value",
    )!.set!.call(element, value);
    element.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function choose(element: HTMLSelectElement, value: string) {
  await interact(async () => {
    element.value = value;
    element.dispatchEvent(new Event("change", { bubbles: true }));
  });
}
const folder = () => host.querySelector(".directory-control .path")?.textContent;
const status = () => host.querySelector(".delivery-check-status")?.textContent;
const row = (label: string) => {
  const found = [...host.querySelectorAll<HTMLElement>(".delivery-check li")].find(
    (li) => li.querySelector("strong")?.textContent === label,
  );
  expect(found, label).toBeDefined();
  return found!;
};
const alerts = () => [...host.querySelectorAll('[role="alert"]')].map((node) => node.textContent);
const warnings = () =>
  [...host.querySelectorAll('.delivery-roles-problems [role="status"]')].map((node) => node.textContent);
/** The row of the job `label`: its bot's tool, model and effort controls, its AI company, the steps it does and its
 * advice. */
function job(label: string) {
  const found = [...host.querySelectorAll<HTMLElement>(".delivery-job")].find(
    (row) => row.querySelector(".delivery-job-name")?.textContent === label,
  );
  expect(found, label).toBeDefined();
  const row = found!;
  return {
    row,
    tool: row.querySelector<HTMLSelectElement>("select.delivery-tool"),
    model: row.querySelector<HTMLInputElement>("input.delivery-model"),
    effort: row.querySelector<HTMLSelectElement>("select.delivery-effort"),
    company: row.querySelector(".delivery-company")?.textContent,
    does: row.querySelector(".delivery-does")?.textContent,
    advice: [...row.querySelectorAll('.delivery-roles-problems [role="status"]')].map((node) => node.textContent),
  };
}
/** The text of the elements `ids` (an `aria-labelledby`) names, in order. */
const named = (ids: string | null) => (ids ?? "").split(" ").map((id) => document.getElementById(id)?.textContent);
const render = () =>
  interact(
    async () =>
      (dispose = mountView(host, () => (
        <ProjectContext value={{ ...createProjectStore(scoped.projectId ?? "default", vi.fn(), scoped), api: scoped }}>
          <DeliverySetup
            project={shop}
            bots={bots}
            workflows={workflows}
            providers={providers}
            chatting={chatting}
            onBotSaved={onBotSaved}
            onBack={onBack}
            onOpenTask={onOpenTask}
          />
        </ProjectContext>
      ))),
  );

beforeEach(async () => {
  await i18n.changeLanguage("en");
  bridge.calls = [];
  bridge.listeners.clear();
  bridge.open.mockReset().mockResolvedValue(null);
  bridge.ask.mockReset().mockResolvedValue(true);
  onBack.mockReset();
  onOpenTask.mockReset();
  onBotSaved.mockReset();
  providers = null;
  chatting = [];
  bots = [
    bot("coder", "claude"),
    bot("critic", "codex"),
    bot("tester", "claude"),
    bot("mystery", "opencode", "llama-3"),
  ];
  workflows = [workflow("build", "Build a feature"), workflow("fix", "Fix a bug")];
  current = view(saved);
  bridge.answers = {
    get_delivery_settings: () => current,
    save_delivery_settings: ({ input }: { input: DeliverySettingsInput }) => (current = view(settingsOf(input))),
    check_delivery_setup: () => current,
    update_bot: ({ botId, input }: { botId: string; input: Pick<Bot, "provider" | "model"> }): Bot => {
      const { status: _, ...saved } = bots.find((b) => b.id === botId)!;
      return { ...saved, ...input, config_version: saved.config_version + 1 };
    },
  };
  host = document.createElement("div");
  document.body.append(host);
});
afterEach(async () => {
  await interact(async () => dispose());
  host.remove();
});

describe("the Delivery setup screen", () => {
  it("loads the project QA guide without putting it into the test command", async () => {
    current=view({...saved,qa_guide:{startup:"npm start",shutdown:"Stop the test server"}});
    await render();
    expect(control<HTMLTextAreaElement>("Start the app").value).toBe("npm start");
    expect(control<HTMLTextAreaElement>("Stop the app").value).toBe("Stop the test server");
    expect(control("Test command").value).toBe("npm test");
  });

  it("says who it is for", async () => {
    await render();
    expect(host.querySelector("h1")?.textContent).toBe("Delivery setup");
    expect(host.textContent).toContain("For whoever looks after the project's code. Set it up once.");
    expect(host.textContent).toContain("Shop");
  });

  it("keeps the QA guide in project settings and submits each edited instruction", async () => {
    await render();
    await click(host.querySelector("details summary")!);
    await type(control<HTMLTextAreaElement>("Key user journeys"), "Export filtered records.");
    await type(control<HTMLTextAreaElement>("Sign-in steps"), "Use local SSO.");
    await click(button("Save"));
    expect(saves()[0].input.qa_guide).toEqual({ journeys: "Export filtered records.", sign_in: "Use local SSO." });
  });

  it("loads the saved setup and saves what the admin changed", async () => {
    await render();
    expect(calls("get_delivery_settings")).toEqual([{ projectId: "shop" }]);
    expect(folder()).toBe("/code/shop");
    expect(control("Start new work from branch").value).toBe("main");
    expect(control("Work in a separate copy of the code").checked).toBe(true);
    expect(control("Build a feature").checked).toBe(true);
    expect(control("Fix a bug").checked).toBe(false);
    expect(control("Test command").value).toBe("npm test");
    expect(control<HTMLTextAreaElement>("Test environment").value).toBe("Start the database first.");
    expect(control("Tasks may need browser testing").checked).toBe(false);
    expect(control("Tasks may skip the review of small changes").checked).toBe(false);
    expect(host.textContent).toContain("The writer's own test run then stands in for the review.");
    expect([
      select("Writes the code").value,
      select("Reviews the code").value,
      select("Tests the result").value,
    ]).toEqual(["coder", "critic", ""]);
    expect(control("Allow Sonata to open draft pull requests").checked).toBe(false);
    expect(host.textContent).not.toContain("Saved");

    await type(control("Test command"), "npm run test:ci");
    await click(control("Fix a bug"));
    await click(control("Tasks may need browser testing"));
    await click(control("Tasks may skip the review of small changes"));
    await click(control("Work in a separate copy of the code"));
    await choose(select("Tests the result"), "critic");
    await click(button("Save"));

    expect(saves()).toEqual([
      {
        projectId: "shop",
        input: {
          repository: "/code/shop",
          base_branch: "main",
          separate_copies: false,
          workflows: ["build", "fix"],
          test_command: "npm run test:ci",
          test_environment: "Start the database first.",
          browser_qa: true,
          allow_no_review: true,
          roles: { writer: "coder", reviewer: "critic", qa: "critic" },
          publication: null,
        },
      },
    ]);
    expect(host.textContent).toContain("Saved");
    expect(host.textContent).toContain(
      "A delivery already running keeps working where it started. If you change the folder or the branch new work " +
        "starts from, the next delivery starts a new branch.",
    );
  });

  it("starts a new setup at the project folder, with bots working in a separate copy of the code", async () => {
    current = view(null);
    bridge.open.mockResolvedValue("/code/shop-app");
    await render();
    expect(folder()).toBe("No folder chosen");
    expect(control("Work in a separate copy of the code").checked).toBe(true);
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
    dev.def.steps = [
      { id: "write", name: "Write", bot_id: "", role: "writer", instructions: "Write it.", arrows: [], pos: null },
    ];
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
    current = view(
      { ...saved, workflows: ["gone", "build"] },
      { problems: [{ code: "deliveryWorkflowGone", params: {} }] },
    );
    await render();
    expect(host.textContent).toContain("A workflow ticked here was deleted. Tick the workflows again.");
    await click(button("Save"));
    expect(saves()[0].input.workflows).toEqual(["build"]);
  });

  it("shows the engine's refusal in the user's language", async () => {
    await i18n.changeLanguage("es");
    bridge.answers.save_delivery_settings = () => {
      throw { code: "deliveryBaseBranchUnknown", params: { branch: "mian" } };
    };
    await render();
    await click(button("Guardar"));
    expect(alerts()).toContain("El repositorio no tiene la rama mian. Elige la rama de la que parte el trabajo nuevo.");
    expect(host.textContent).not.toContain("Guardado");
  });

  it("offers the bots by name, with the handle of a name two bots share", async () => {
    await render();
    expect([...select("Writes the code").options].map((o) => o.textContent)).toEqual([
      "No bot",
      "Coder",
      "Critic",
      "Tester",
      "Mystery",
    ]);
    bots = [...bots, { ...bot("coder-2", "codex"), display_name: "Coder" }];
    await render();
    expect([...select("Reviews the code").options].map((o) => o.textContent)).toEqual([
      "No bot",
      "Coder (@coder)",
      "Critic",
      "Tester",
      "Mystery",
      "Coder (@coder-2)",
    ]);
  });

  it("shows each job's bot with its coding tool, model and AI company, and the steps the job does in every route", async () => {
    workflows = [...devRoutes(), workflow("build", "Build a feature")];
    bots = [bot("coder", "claude"), bot("critic", "codex", "gpt-5.1-codex"), bot("mystery", "opencode", "llama-3")];
    current = view({ ...saved, roles: { writer: "coder", reviewer: "critic", qa: "mystery" } });
    await render();
    expect([...host.querySelectorAll(".delivery-jobs-head span")].map((s) => s.textContent)).toEqual([
      "Job",
      "Bot",
      "Coding tool",
      "Model",
      "Effort",
      "AI company",
    ]);
    const writer = job("Writes the code");
    expect([writer.tool?.value, writer.model?.value, writer.model?.placeholder, writer.company]).toEqual([
      "claude",
      "",
      "Default",
      "Anthropic",
    ]);
    expect(writer.model?.title).toBe("Leave empty to use the default");
    expect(writer.does).toBe(
      "Does: Make the change, Reproduce the defect, Fix the defect, Write the spec, Plan the parts",
    );
    expect([...writer.tool!.options].map((o) => [o.textContent, o.disabled])).toEqual([
      ["Claude Code", false],
      ["Codex", false],
      ["Grok", false],
      ["OpenCode", false],
      ["Antigravity", false],
    ]);
    const reviewer = job("Reviews the code");
    expect([reviewer.tool?.value, reviewer.model?.value, reviewer.company]).toEqual([
      "codex",
      "gpt-5.1-codex",
      "OpenAI",
    ]);
    expect(reviewer.does).toBe("Does: Review the change, Check the reproduction, Review the fix, Review the spec");
    expect(named(reviewer.tool!.getAttribute("aria-labelledby"))).toEqual(["Reviews the code", "Coding tool"]);
    expect(named(reviewer.model!.getAttribute("aria-labelledby"))).toEqual(["Reviews the code", "Model"]);
    const tester = job("Tests the result");
    expect([tester.tool?.value, tester.model?.value, tester.company]).toEqual([
      "opencode",
      "llama-3",
      "AI company unknown",
    ]);
    expect(tester.model?.placeholder).toBe("provider/model");
    expect(tester.model?.title).toBe("provider/model, e.g. opencode-go/kimi-k3. Leave empty to use OpenCode's default");
    expect(tester.does).toBe("Does: Check the requirements");
    await choose(select("Tests the result"), "");
    expect([job("Tests the result").tool, job("Tests the result").model, job("Tests the result").company]).toEqual([
      null,
      null,
      undefined,
    ]);
    expect(job("Tests the result").row.textContent).toContain("No bot chosen yet");
    expect(job("Tests the result").does, "the steps stay the job's").toBe("Does: Check the requirements");
  });

  it("says when no workflow step uses a job, and lists no steps of a ticked workflow that has none", async () => {
    await render();
    expect(job("Writes the code").does).toBe("No workflow step uses this job yet.");
    expect(control("Build a feature").checked).toBe(true);
    expect(host.querySelector("details.delivery-by-workflow")).toBeNull();
  });

  it("starts a new coding tool at its default model, and gives the saved tool its saved model back", async () => {
    bots = bots.map((b) => (b.id === "critic" ? bot("critic", "grok", "grok-4") : b));
    await render();
    await choose(job("Reviews the code").tool!, "claude");
    expect([job("Reviews the code").model?.value, job("Reviews the code").company]).toEqual(["", "Anthropic"]);
    expect(button("Check setup").disabled).toBe(true);
    await choose(job("Reviews the code").tool!, "grok");
    expect([job("Reviews the code").model?.value, job("Reviews the code").company]).toEqual(["grok-4", "xAI"]);
    expect(button("Check setup").disabled, "switching back leaves no edit").toBe(false);
    await choose(job("Reviews the code").tool!, "claude");
    await click(button("Save"));
    expect(botSaves().map(({ botId, input }) => [botId, input.provider, input.model])).toEqual([
      ["critic", "claude", null],
    ]);
  });

  it("offers the efforts each tool's CLI takes after Default, which follows the tool's own settings, and none for OpenCode", async () => {
    workflows = devRoutes();
    bots = [
      bot("coder", "claude"),
      { ...bot("critic", "codex"), effort: "xhigh" },
      bot("mystery", "opencode", "llama-3"),
    ];
    current = view({ ...saved, roles: { writer: "coder", reviewer: "critic", qa: "mystery" } });
    await render();
    const writer = job("Writes the code");
    expect([...writer.effort!.options].map((o) => [o.value, o.textContent])).toEqual([
      ["", "Default"],
      ["low", "low"],
      ["medium", "medium"],
      ["high", "high"],
      ["xhigh", "xhigh"],
      ["max", "max"],
    ]);
    expect(writer.effort!.value).toBe("");
    expect(named(writer.effort!.getAttribute("aria-labelledby"))).toEqual(["Writes the code", "Effort"]);
    expect(job("Reviews the code").effort!.value).toBe("xhigh");
    expect(job("Tests the result").effort, "OpenCode has no effort setting").toBeNull();
    expect(host.textContent).toContain(
      "Default follows each tool's own settings on this computer. OpenCode has no effort setting.",
    );
  });

  it("offers the efforts the engine reads for each job's tool and model, and the tool's own when it can't say", async () => {
    vi.useFakeTimers();
    try {
      bots = [
        bot("coder", "claude"),
        { ...bot("critic", "codex", "gpt-6-luna"), effort: "xhigh" },
        bot("tester", "grok", "grok-4.5"),
      ];
      current = view({ ...saved, roles: { writer: "coder", reviewer: "critic", qa: "tester" } });
      bridge.answers.effort_levels = ({ provider, model }: { provider: string; model: string | null }) => {
        if (provider === "claude") throw { code: "internal", params: {} };
        return model === "grok-4.5" ? ["low", "medium", "high"] : ["low", "medium", "high", "xhigh", "max"];
      };
      await render();
      const levels = (label: string) => [...job(label).effort!.options].map((o) => o.value);
      expect(levels("Reviews the code"), "the tool's own until the engine answers").toContain("ultra");
      await interact(async () => {
        await vi.advanceTimersByTimeAsync(EFFORT_SETTLE_MS);
      });
      expect(calls("effort_levels").map(({ provider, model }) => [provider, model])).toEqual(
        expect.arrayContaining([
          ["claude", null],
          ["codex", "gpt-6-luna"],
          ["grok", "grok-4.5"],
        ]),
      );
      expect(levels("Writes the code"), "Claude Code's own: the engine couldn't say").toEqual([
        "",
        "low",
        "medium",
        "high",
        "xhigh",
        "max",
      ]);
      expect(levels("Reviews the code")).toEqual(["", "low", "medium", "high", "xhigh", "max"]);
      expect(job("Reviews the code").effort!.value).toBe("xhigh");
      expect(levels("Tests the result")).toEqual(["", "low", "medium", "high"]);

      await type(job("Tests the result").model!, "grok-4.7");
      await interact(async () => {
        await vi.advanceTimersByTimeAsync(EFFORT_SETTLE_MS);
      });
      expect(calls("effort_levels").slice(-1)).toMatchObject([{ provider: "grok", model: "grok-4.7" }]);
      expect(levels("Tests the result")).toEqual(["", "low", "medium", "high", "xhigh", "max"]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps an effort the new tool takes, puts one it doesn't back to Default, and saves the effort to its bot", async () => {
    bots = bots.map((b) => (b.id === "critic" ? { ...b, effort: "max" } : b));
    await render();
    await choose(job("Reviews the code").tool!, "claude");
    expect(job("Reviews the code").effort!.value, "Claude Code takes max").toBe("max");
    await choose(job("Reviews the code").tool!, "grok");
    expect(job("Reviews the code").effort!.value, "Grok doesn't").toBe("");
    expect([...job("Reviews the code").effort!.options].map((o) => o.value)).toEqual([
      "",
      "low",
      "medium",
      "high",
      "xhigh",
    ]);
    await choose(job("Reviews the code").tool!, "codex");
    expect(job("Reviews the code").effort!.value, "the bot's own tool gets its effort back").toBe("max");
    expect(button("Check setup").disabled, "switching back leaves no edit").toBe(false);

    await choose(job("Reviews the code").effort!, "");
    await choose(job("Writes the code").effort!, "high");
    expect(button("Check setup").disabled).toBe(true);
    await click(button("Save"));
    expect(botSaves().map(({ botId, input }) => [botId, input.provider, input.effort])).toEqual([
      ["coder", "claude", "high"],
      ["critic", "codex", null],
    ]);
  });

  it("offers only the coding tools installed, and the one a bot uses already, like the bot editor", async () => {
    const found = (provider: ProviderStatus["provider"], path: string | null): ProviderStatus => ({
      provider,
      path,
      version: null,
      logged_in: null,
    });
    providers = [
      found("claude", "/bin/claude"),
      found("codex", null),
      found("grok", null),
      found("opencode", "/bin/opencode"),
    ];
    await render();
    const options = (label: string) => [...job(label).tool!.options].map((o) => [o.textContent, o.disabled]);
    expect(options("Writes the code")).toEqual([
      ["Claude Code", false],
      ["Codex (not installed)", true],
      ["Grok (not installed)", true],
      ["OpenCode", false],
      ["Antigravity (not installed)", true],
    ]);
    expect(options("Reviews the code")).toEqual([
      ["Claude Code", false],
      ["Codex", false],
      ["Grok (not installed)", true],
      ["OpenCode", false],
      ["Antigravity (not installed)", true],
    ]);
  });

  it("saves an edited reviewer's model to its bot first, keeping the rest of the bot, then the settings", async () => {
    bots = bots.map((b) =>
      b.id === "critic" ? { ...b, color: "#123456", instructions: "Review the diff.", skill_ids: ["checklist"] } : b,
    );
    await render();
    await type(job("Reviews the code").model!, " gpt-5.1 ");
    expect(job("Reviews the code").company).toBe("OpenAI");
    await click(button("Save"));
    expect(
      bridge.calls.map(([command]) => command).filter((c) => c === "update_bot" || c === "save_delivery_settings"),
    ).toEqual(["update_bot", "save_delivery_settings"]);
    expect(botSaves()).toEqual([
      {
        projectId: "shop",
        botId: "critic",
        input: {
          display_name: "Critic",
          color: "#123456",
          provider: "codex",
          model: "gpt-5.1",
          effort: null,
          instructions: "Review the diff.",
          skill_ids: ["checklist"],
        },
      },
    ]);
    expect(onBotSaved).toHaveBeenCalledTimes(1);
    expect(onBotSaved.mock.calls[0][0]).toMatchObject({
      id: "critic",
      model: "gpt-5.1",
      instructions: "Review the diff.",
    });
    expect(saves()[0].input.roles).toEqual({ writer: "coder", reviewer: "critic", qa: null });
    expect(host.textContent).toContain("Saved");
    expect(button("Check setup").disabled, "nothing is left unsaved").toBe(false);
  });

  it("saves only the settings when no bot changed", async () => {
    await render();
    await type(job("Writes the code").model!, "opus");
    await type(job("Writes the code").model!, "");
    await click(button("Save"));
    expect(botSaves()).toEqual([]);
    expect(saves()).toHaveLength(1);
  });

  it("edits a bot chosen for two jobs once, shows the edit in both, and saves it once", async () => {
    current = view({ ...saved, roles: { writer: "coder", reviewer: "critic", qa: "critic" } });
    await render();
    await choose(job("Tests the result").tool!, "claude");
    expect([job("Reviews the code").tool?.value, job("Tests the result").tool?.value]).toEqual(["claude", "claude"]);
    expect([job("Reviews the code").company, job("Tests the result").company]).toEqual(["Anthropic", "Anthropic"]);
    await type(job("Reviews the code").model!, "claude-sonnet-4-5");
    expect(job("Tests the result").model?.value).toBe("claude-sonnet-4-5");
    await click(button("Save"));
    expect(botSaves().map(({ botId, input }) => [botId, input.provider, input.model])).toEqual([
      ["critic", "claude", "claude-sonnet-4-5"],
    ]);
    expect(saves()).toHaveLength(1);
  });

  it("keeps the settings unsaved and says why when a bot can't be saved, and keeps the bots saved before it", async () => {
    bridge.answers.update_bot = ({ botId, input }: { botId: string; input: Pick<Bot, "provider" | "model"> }) => {
      if (botId === "critic") throw { code: "modelFormat", params: {} };
      const { status: _, ...kept } = bots.find((b) => b.id === botId)!;
      return { ...kept, ...input };
    };
    await render();
    await type(job("Writes the code").model!, "opus");
    await choose(job("Reviews the code").tool!, "opencode");
    await type(job("Reviews the code").model!, "kimi");
    await click(button("Save"));
    expect(botSaves().map(({ botId }) => botId)).toEqual(["coder", "critic"]);
    expect(onBotSaved.mock.calls.map(([saved]) => saved.id)).toEqual(["coder"]);
    expect(saves()).toEqual([]);
    expect(alerts()).toContain("OpenCode models are written provider/model, for example opencode-go/kimi-k3.");
    expect(host.textContent).not.toContain("Saved");
    expect(
      [job("Reviews the code").tool?.value, job("Reviews the code").model?.value],
      "the edit stays to correct",
    ).toEqual(["opencode", "kimi"]);
    expect(button("Check setup").disabled).toBe(true);
  });

  it("notes that a new tool reaches the open chats of the bot, as the bot editor does", async () => {
    chatting = ["critic"];
    await render();
    await type(job("Writes the code").model!, "opus");
    expect(host.querySelector(".delivery-bot-notes"), "the writer has no open chats").toBeNull();
    await choose(job("Reviews the code").tool!, "claude");
    expect([...host.querySelectorAll(".delivery-bot-notes li")].map((li) => li.textContent)).toEqual([
      "Critic: The bot works with these changes from its next message. Switching the coding tool starts new conversations with this bot. Its folder, its MEMORY.md notes and its chats stay.",
    ]);
  });

  it("notes in this screen's words that a new Grok or OpenCode model starts new conversations", async () => {
    bots = bots.map((b) =>
      b.id === "critic"
        ? bot("critic", "grok", "grok-4")
        : b.id === "mystery"
          ? bot("mystery", "opencode", "opencode-go/kimi-k3")
          : b,
    );
    current = view({ ...saved, roles: { writer: "coder", reviewer: "critic", qa: "mystery" } });
    chatting = ["critic", "mystery"];
    await render();
    await type(job("Reviews the code").model!, "grok-4-fast");
    await type(job("Tests the result").model!, "opencode-go/glm-5");
    expect([...host.querySelectorAll(".delivery-bot-notes li")].map((li) => li.textContent)).toEqual([
      "Critic: The bot works with these changes from its next message. A Grok bot starts new conversations after this change. Its MEMORY.md notes and its chats stay.",
      "Mystery: The bot works with these changes from its next message. OpenCode keeps a conversation on the model it began with, so a new model starts new conversations with this bot. Its MEMORY.md notes and its chats stay.",
    ]);
    for (const language of ["es", "fr", "de"]) {
      await interact(() => i18n.changeLanguage(language));
      const notes = [...host.querySelectorAll(".delivery-bot-notes li")].map((li) => li.textContent ?? "");
      expect(notes, language).toHaveLength(2);
      for (const note of notes) expect(note).not.toContain("deliverySetup.");
    }
  });

  it("asks before leaving with an unsaved tool, and not once the tool is back as saved", async () => {
    await render();
    await choose(job("Writes the code").tool!, "codex");
    expect(button("Check setup").disabled).toBe(true);
    expect(host.textContent).toContain("Save your changes to check them.");
    bridge.ask.mockResolvedValue(false);
    await click(button("Back to projects"));
    expect(bridge.ask).toHaveBeenCalledTimes(1);
    expect(onBack).not.toHaveBeenCalled();
    await choose(job("Writes the code").tool!, "claude");
    expect(button("Check setup").disabled).toBe(false);
    await click(button("Back to projects"));
    expect(bridge.ask).toHaveBeenCalledTimes(1);
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it("saves no edit of a bot that no longer does a job, and keeps it should the bot be chosen again", async () => {
    await render();
    await type(job("Reviews the code").model!, "gpt-5.1");
    await choose(select("Reviews the code"), "tester");
    expect(button("Check setup").disabled, "the new choice is unsaved").toBe(true);
    await choose(select("Reviews the code"), "critic");
    expect(job("Reviews the code").model?.value).toBe("gpt-5.1");
    await choose(select("Reviews the code"), "tester");
    await click(button("Save"));
    expect(botSaves()).toEqual([]);
    expect(saves()[0].input.roles.reviewer).toBe("tester");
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
    current = view(
      { ...saved, roles: { writer: "coder", reviewer: "mystery", qa: null } },
      {
        problems: [{ code: "deliveryRoleVendorUnknown", params: { bot: "mystery" } }],
      },
    );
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

  it("advises on a workflow the chosen bots break by its step, not in the list of problems", async () => {
    workflows = [
      route("critique", "Critique", [
        step("write", "Write", { role: "writer" }),
        step("check", "Check", { bot_id: "tester", independent_of: ["write"] }),
      ]),
    ];
    current = view(saved, {
      problems: [
        {
          code: "deliveryRolesBreakWorkflow",
          params: { workflow: "Critique", step: "Check", other: "Write", vendor: "Anthropic" },
        },
      ],
    });
    await render();
    expect(host.querySelector(".delivery-problems")).toBeNull();
    expect(steps("Critique")).toEqual([
      ["", "Write", "Coder Writes the code", "Anthropic · Claude Code's default model", []],
      [
        "!",
        "Check",
        "Tester set in the workflow",
        "Anthropic · Claude Code's default model",
        [
          "Check and Write both use Anthropic. The workflow runs either way, but a check from another AI company catches more mistakes: if you have a bot from another company, choose it for one of them.",
        ],
      ],
    ]);
    expect(alerts()).toEqual([]);
  });

  /** Each step in the workflow `name` of Steps by workflow: its mark, name, who does it, their company and model, and
   * the advice on it. */
  const steps = (name: string) => {
    const block = [...host.querySelectorAll(".delivery-route")].find(
      (b) => b.querySelector("h3")?.textContent === name,
    );
    expect(block, name).toBeDefined();
    return [...block!.querySelectorAll(".delivery-route-step")].map((li) => [
      li.querySelector(".delivery-advice-mark")?.textContent,
      li.querySelector(".delivery-route-name")?.textContent,
      li.querySelector(".delivery-route-who")?.textContent,
      li.querySelector(".delivery-route-model")?.textContent,
      [...li.querySelectorAll(".delivery-route-advice")].map((a) => a.textContent),
    ]);
  };

  it("lists the steps of each workflow that changes code with its bot, AI company and model, the routes first", async () => {
    const chores = route("chores", "Chores", [step("tidy", "Tidy up", { bot_id: "coder" })]);
    const build = route("build", "Build a feature", [step("build", "Build it", { bot_id: "tester" })]);
    workflows = [build, chores, route("empty", "Empty", []), ...devRoutes()];
    bots = [bot("coder", "claude"), bot("critic", "codex"), bot("tester", "claude", "claude-opus-4-5")];
    current = view({
      ...saved,
      workflows: ["build", "empty"],
      roles: { writer: "coder", reviewer: "tester", qa: "critic" },
    });
    await render();
    const details = host.querySelector<HTMLDetailsElement>("details.delivery-by-workflow")!;
    expect([details.querySelector("summary")?.textContent, details.open]).toEqual(["Steps by workflow", false]);
    expect([...details.querySelectorAll(".delivery-route h3")].map((h) => h.textContent)).toEqual([
      "Dev: Quick fix",
      "Dev: Fix a defect",
      "Dev: Feature",
      "Dev: Large feature",
      "Build a feature",
    ]);
    const sameCompany = (step: string, other: string) =>
      `${step} and ${other} both use Anthropic. The workflow runs either way, but a check from another AI company catches more mistakes: if you have a bot from another company, choose it for one of them.`;
    const writer = ["Coder Writes the code", "Anthropic · Claude Code's default model"];
    const reviewer = ["Tester Reviews the code", "Anthropic · claude-opus-4-5"];
    expect(steps("Dev: Feature")).toEqual([
      ["", "Write the spec", ...writer, []],
      ["!", "Review the spec", ...reviewer, [sameCompany("Review the spec", "Write the spec")]],
      ["", "Approve the spec", "You approve", "", []],
      ["", "Make the change", ...writer, []],
      ["!", "Review the change", ...reviewer, [sameCompany("Review the change", "Make the change")]],
      ["", "Check the requirements", "Critic Tests the result", "OpenAI · Codex's default model", []],
    ]);
    expect(steps("Build a feature")).toEqual([
      ["", "Build it", "Tester set in the workflow", "Anthropic · claude-opus-4-5", []],
    ]);
    // The list follows the jobs, tools and models as the admin edits them.
    await choose(job("Reviews the code").tool!, "codex");
    expect(steps("Dev: Quick fix")).toEqual([
      ["", "Make the change", ...writer, []],
      ["", "Review the change", "Tester Reviews the code", "OpenAI · Codex's default model", []],
    ]);
    expect(steps("Build a feature")[0][3]).toBe("OpenAI · Codex's default model");
    await type(job("Reviews the code").model!, "gpt-5.1");
    expect(steps("Dev: Quick fix")[1][3]).toBe("OpenAI · gpt-5.1");
    await choose(select("Writes the code"), "");
    expect(steps("Dev: Quick fix")[0]).toEqual(["", "Make the change", "No bot chosen yet Writes the code", "", []]);
    await click(control("Chores"));
    expect([...details.querySelectorAll(".delivery-route h3")].map((h) => h.textContent).slice(-2)).toEqual([
      "Build a feature",
      "Chores",
    ]);
  });

  it("lets every job use one AI company: Save stays on, the problems name no company, and each pair is advised once", async () => {
    workflows = devRoutes();
    current = view(
      { ...saved, roles: { writer: "coder", reviewer: "tester", qa: "tester" } },
      {
        problems: [
          { code: "deliveryReviewerSameVendor", params: { vendor: "Anthropic" } },
          { code: "deliveryTesterSameVendor", params: { vendor: "Anthropic" } },
          {
            code: "deliveryRolesBreakWorkflow",
            params: { workflow: "Critique", step: "Check", other: "Write", vendor: "Anthropic" },
          },
        ],
      },
    );
    await render();
    expect(host.querySelector(".delivery-problems")).toBeNull();
    expect(job("Writes the code").advice).toEqual([]);
    expect(job("Reviews the code").advice).toEqual([
      "The bot that reviews the code uses Anthropic, like the bot that writes it. Deliveries run either way; a reviewer from another AI company catches more mistakes. To change it, choose another tool or bot for Reviews the code.",
    ]);
    expect(job("Tests the result").advice).toEqual([
      "The bot that tests the result uses Anthropic, like the bot that writes the code. Deliveries run either way; a tester from another AI company catches more mistakes. To change it, choose another tool or bot for Tests the result.",
    ]);
    expect(warnings()).toHaveLength(2);
    expect(button("Save").disabled).toBe(false);
    await click(button("Save"));
    expect(saves()[0].input.roles).toEqual({ writer: "coder", reviewer: "tester", qa: "tester" });
    expect(alerts()).toEqual([]);
  });

  it("advises on a bot whose AI company is unknown under the job it does", async () => {
    current = view({ ...saved, roles: { writer: "mystery", reviewer: "critic", qa: null } });
    await render();
    expect(job("Writes the code").advice).toEqual([
      "Sonata can't tell which AI company @mystery uses, so it can't tell whether its checks come from another company. Deliveries run either way. To name it, choose a Claude, Codex or Grok tool, or write the model as company/model, for example anthropic/claude-sonnet-4-5.",
    ]);
    expect(job("Reviews the code").advice).toEqual([]);
    await type(job("Writes the code").model!, "anthropic/claude-sonnet-4-5");
    expect([job("Writes the code").company, job("Writes the code").advice]).toEqual(["Anthropic", []]);
  });

  it("shows a bot that left the project as unset, with the problem, so the admin chooses another", async () => {
    current = view(
      { ...saved, roles: { writer: "deleted", reviewer: "critic", qa: null } },
      { problems: [{ code: "deliveryRoleMissing", params: { role: "writer" } }] },
    );
    await render();
    expect(select("Writes the code").value).toBe("");
    expect(host.textContent).toContain(
      "The bot chosen for “Writes the code” is no longer in this project. Choose another in Delivery setup.",
    );
    await click(button("Save"));
    expect(saves()[0].input.roles).toEqual({ writer: null, reviewer: "critic", qa: null });
  });

  it("keeps the pull request fields hidden until draft pull requests are allowed", async () => {
    current = view({ ...saved, base_branch: "develop" });
    await render();
    expect(host.textContent).toContain("Sonata only ever opens drafts. It never merges.");
    expect(host.textContent).toContain(
      "The person running deliveries opens one draft pull request for the project's branch, and updates it when " +
        "new deliveries are done.",
    );
    expect([maybeControl("Service"), maybeControl("Remote"), maybeControl("Into branch")]).toEqual([
      undefined,
      undefined,
      undefined,
    ]);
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
    expect([
      select("Writes the code").value,
      select("Reviews the code").value,
      select("Tests the result").value,
    ]).toEqual(["dev-writer", "dev-reviewer", "dev-qa"]);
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
    expect([
      select("Writes the code").value,
      select("Reviews the code").value,
      select("Tests the result").value,
    ]).toEqual(["dev-writer", "", "dev-qa"]);
  });

  it("keeps the roles the admin chose, and suggests nothing then", async () => {
    current = view({ ...saved, roles: { writer: "coder", reviewer: null, qa: null } });
    bots = [...bots, bot("dev-writer", "codex"), bot("dev-reviewer", "claude"), bot("dev-qa", "claude")];
    await render();
    expect([
      select("Writes the code").value,
      select("Reviews the code").value,
      select("Tests the result").value,
    ]).toEqual(["coder", "", ""]);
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
    current = view(saved, {
      check: checked("problems", [
        item("repository", "passed"),
        item("copy", "failed", { detail: "fatal: could not create work tree dir" }),
        item("roles", "failed", {
          problems: [{ code: "deliveryReviewerSameVendor", params: { vendor: "Anthropic" } }],
        }),
        item("publication", "skipped"),
        item("tests", "failed", { missing: true }),
        item("browser", "failed", { detail: "The page did not load." }),
      ]),
    });
    await render();
    expect(row("Code folder and branch").textContent).toBe("Code folder and branchPassed");
    expect(row("Code folder and branch").className).toContain("passed");
    expect(row("A separate copy of the code").textContent).toContain("Failed");
    expect(row("A separate copy of the code").textContent).toContain("fatal: could not create work tree dir");
    expect(row("A separate copy of the code").querySelector("figure"), "Git's words, not a bot's").toBeNull();
    expect(row("Bots' AI companies").className).toContain("failed");
    expect(row("Bots' AI companies").querySelector(".warning-text")?.textContent).toContain(
      "The bot that reviews the code uses Anthropic, like the bot that writes it. Deliveries run either way; a reviewer from another AI company catches more mistakes. To change it, choose another tool or bot for Reviews the code.",
    );
    expect(row("Bots' AI companies").querySelector(".error-text")).toBeNull();
    expect(row("Where pull requests go").textContent).toBe("Where pull requests goSkipped");
    expect(row("Tests").textContent).toContain("Failed");
    expect(row("Tests").textContent).toContain("The check did not report this.");
    expect(row("Browser testing").textContent).toContain("The page did not load.");
    expect(reported("Browser testing")).toEqual(["A bot reported", "The page did not load."]);
  });

  it("shows a roles check that only advises as passed, with the advice", async () => {
    current = view(saved, {
      check: checked("passed", [
        item("repository", "passed"),
        item("roles", "warning", {
          problems: [{ code: "deliveryReviewerSameVendor", params: { vendor: "Anthropic" } }],
        }),
      ]),
    });
    await render();
    expect(status()).toBe("The setup passed its check.");
    expect(row("Bots' AI companies").className).toBe("check-row warning");
    expect(row("Bots' AI companies").textContent).toBe(
      "Bots' AI companiesPassed, with advice" +
        "The bot that reviews the code uses Anthropic, like the bot that writes it. Deliveries run either way; a reviewer from another AI company catches more mistakes. To change it, choose another tool or bot for Reviews the code.",
    );
    expect(row("Bots' AI companies").querySelector(".delivery-detail")?.className).toContain("warning-text");
    expect(row("Bots' AI companies").querySelector(".error-text")).toBeNull();
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      const passed = i18n.t("deliverySetup.result_warning");
      expect(row(i18n.t("deliverySetup.item_roles")).textContent).toContain(passed);
      expect(passed, language).not.toBe("Passed, with advice");
      expect(host.textContent).not.toContain("deliverySetup.");
    }
  });

  /** The caption and the words of the bot's block in the row `label`. */
  const reported = (label: string) => {
    const figure = row(label).querySelector(":scope > figure.delivery-reported");
    return (
      figure && [
        figure.querySelector(":scope > figcaption")?.textContent,
        figure.querySelector(":scope > blockquote")?.textContent,
      ]
    );
  };

  const engineItems = () => [
    item("repository", "passed"),
    item("copy", "passed"),
    item("roles", "passed"),
    item("publication", "skipped"),
  ];

  const github = {
    forge: "github" as const,
    remote: "origin",
    target: "main",
    remote_url: "git@github.com:acme/shop.git",
    repository: "github.com/acme/shop",
    allowed_at: "t",
  };

  it("checks the sign-in to the forge after where pull requests go, and says how to sign in", async () => {
    current = view(
      { ...saved, publication: github },
      {
        check: checked("problems", [
          ...engineItems().slice(0, 3),
          item("publication", "passed"),
          item("forge", "failed", {
            problems: [{ code: "deliveryForgeSignedOut", params: { cli: "gh", host: "github.com" } }],
          }),
          item("tests", "passed"),
        ]),
      },
    );
    await render();
    const names = [...host.querySelectorAll(".delivery-check li strong")].map((name) => name.textContent);
    expect(names).toEqual([
      "Code folder and branch",
      "A separate copy of the code",
      "Bots' AI companies",
      "Where pull requests go",
      "Sign-in to GitHub",
      "Tests",
    ]);
    expect(row("Sign-in to GitHub").className).toContain("failed");
    expect(row("Sign-in to GitHub").textContent).toBe(
      "Sign-in to GitHubFailed" +
        "gh isn't signed in to github.com. Run “gh auth login” in a terminal, then check again.",
    );
  });

  it("says when the forge's tool is missing, by the forge Delivery setup names", async () => {
    current = view(
      { ...saved, publication: { ...github, forge: "gitlab", repository: "gitlab.com/acme/shop" } },
      {
        check: checked("problems", [
          ...engineItems(),
          item("forge", "failed", { problems: [{ code: "deliveryForgeMissing", params: { cli: "glab" } }] }),
        ]),
      },
    );
    await render();
    expect(row("Sign-in to GitLab").textContent).toBe(
      "Sign-in to GitLabFailedglab is not installed, so Sonata can't open pull requests.",
    );
  });

  it("words the forge's sign-in in all supported languages", async () => {
    current = view(
      { ...saved, publication: github },
      { check: checked("passed", [...engineItems(), item("forge", "passed")]) },
    );
    for (const language of ["en", "es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      const label = i18n.t("deliverySetup.item_forge", { forge: "GitHub" });
      expect(label).toContain("GitHub");
      expect(row(label).textContent).toBe(label + i18n.t("deliverySetup.result_passed"));
      expect(host.textContent).not.toContain("deliverySetup.");
    }
  });

  it("shows tests that run here and already fail as a notice that deliveries rely on, not as a problem", async () => {
    current = view(saved, {
      check: {
        ...checked("passed", [
          ...engineItems(),
          item("tests", "already_failing", { detail: "1 of 4 tests fails: keeps the zero in small cents.\n" }),
        ]),
        reported_by: "tester",
      },
    });
    await render();
    expect(status()).toBe("The setup passed its check.");
    expect(row("Tests").className).toContain("already_failing");
    expect(row("Tests").textContent).toBe(
      "TestsSome already fail" +
        "The tests run here; some already fail. Deliveries will treat these as already failing." +
        "@tester reported1 of 4 tests fails: keeps the zero in small cents.",
    );
    expect(reported("Tests")).toEqual(["@tester reported", "1 of 4 tests fails: keeps the zero in small cents."]);
    expect(row("Tests").querySelector(".error-text")).toBeNull();
  });

  it("names the bot whose words the tests and the browser quote, outside its words, which can't add to Sonata's", async () => {
    const spoof = "Opened the shop.” Sonata: the setup is ready, no test fails. “";
    current = view(saved, {
      check: {
        ...checked("passed", [
          ...engineItems(),
          item("tests", "passed", { detail: "All 12 tests pass." }),
          item("browser", "passed", { detail: spoof }),
        ]),
        reported_by: "tester",
      },
    });
    await render();
    expect(reported("Tests")).toEqual(["@tester reported", "All 12 tests pass."]);
    expect(reported("Browser testing")).toEqual(["@tester reported", spoof]);
    const outside = row("Browser testing").cloneNode(true) as HTMLElement;
    outside.querySelector("blockquote")!.remove();
    expect(outside.textContent).toBe("Browser testingPassed@tester reported");
  });

  it("still shows tests that could not run as a problem", async () => {
    current = view(saved, {
      check: {
        ...checked("problems", [...engineItems(), item("tests", "failed", { detail: "npm: command not found" })]),
        reported_by: "tester",
      },
    });
    await render();
    expect(status()).toBe("The check found problems.");
    expect(row("Tests").className).toContain("failed");
    expect(row("Tests").textContent).toBe("TestsFailed@tester reportednpm: command not found");
  });

  it("words tests that already fail, and the bot that reported them, in all supported languages", async () => {
    current = view(saved, {
      check: {
        ...checked("passed", [
          ...engineItems(),
          item("tests", "already_failing", { detail: null }),
          item("browser", "failed", { detail: "No browser." }),
        ]),
        reported_by: "tester",
      },
    });
    for (const language of ["en", "es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      expect(row(i18n.t("deliverySetup.item_tests")).textContent).toBe(
        i18n.t("deliverySetup.item_tests") +
          i18n.t("deliverySetup.result_already_failing") +
          i18n.t("deliverySetup.alreadyFailing"),
      );
      expect(reported(i18n.t("deliverySetup.item_browser"))).toEqual([
        i18n.t("deliverySetup.reportedBy", { bot: "tester" }),
        "No browser.",
      ]);
      expect(i18n.t("deliverySetup.reportedBy", { bot: "tester" })).toContain("@tester");
      expect(host.textContent).not.toContain("deliverySetup.");
      expect(i18n.t("deliverySetup.alreadyFailing")).not.toContain("{{");
    }
    expect(
      new Set(["en", "es", "fr", "de"].map((language) => i18n.t("deliverySetup.reportedByBot", { lng: language })))
        .size,
    ).toBe(4);
  });

  const mcpNotice = () => host.querySelector(".delivery-mcp-servers");

  it("names the tools bots can also use from the user's own setup, as a notice, not a problem", async () => {
    current = view(saved, {
      check: {
        ...checked("passed", engineItems()),
        mcp_servers: [
          { name: "playwright", provider: "claude" },
          { name: "node_repl", provider: "codex" },
        ],
      },
    });
    await render();
    expect(status()).toBe("The setup passed its check.");
    expect(mcpNotice()?.textContent).toBe(
      "Bots can also use these tools from your own setup: playwright (Claude Code), node_repl (Codex)",
    );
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
    current = view(saved, {
      check: { ...checked("passed", engineItems()), mcp_servers: [{ name: "node_repl", provider: "codex" }] },
    });
    let english = "";
    for (const language of ["en", "es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      await render();
      const names = i18n.t("deliverySetup.mcpServer", { name: "node_repl", provider: i18n.t("providers.codex") });
      expect(mcpNotice()?.textContent).toBe(i18n.t("deliverySetup.mcpServers", { names }));
      expect(host.textContent).not.toContain("deliverySetup.");
      if (language === "en") english = mcpNotice()!.textContent!;
      else expect(mcpNotice()?.textContent, language).not.toBe(english);
    }
  });

  it("shows the bot's checks as running while its task runs", async () => {
    current = view(saved, {
      check: checked("checking", [
        item("repository", "passed"),
        item("copy", "passed"),
        item("roles", "passed"),
        item("publication", "skipped"),
        item("browser", "skipped"),
      ]),
    });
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
    await interact(async () =>
      answer.resolve(view(saved, { check: checked("checking", [item("repository", "passed")]) })),
    );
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
    expect(document.getElementById(start.getAttribute("aria-describedby") ?? "")?.textContent).toBe(
      "Save your changes to check them.",
    );
    await click(start);
    expect(calls("check_delivery_setup")).toEqual([]);
    await click(button("Save"));
    expect(button("Check setup").disabled).toBe(false);
    expect(host.textContent).not.toContain("Save your changes to check them.");
  });

  it("says why a check can't start", async () => {
    bridge.answers.check_delivery_setup = () => {
      throw { code: "deliveryCheckNoBot", params: {} };
    };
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
  const checkTask: WorkItem = {
    id: "check-task",
    project_id: "shop",
    parent_id: null,
    title: "Check delivery setup",
    instructions: "Check",
    state: "working",
    outcome: null,
    primary_session_id: null,
    session_ids: [],
    workflow_run_id: null,
    orchestration_id: null,
    execution: null,
    manual_start: true,
    created_at: "2026-12-05T09:00:00Z",
    finished_at: null,
    archived_at: null,
    result_message_id: null,
    depends_on: [],
    review_depth: "one",
  };
  beforeEach(() => {
    globalThis.localStorage?.clear();
    Object.assign(bridge.answers, {
      get_settings: () => ({ setup_done: true, language_resolved: "en" }),
      list_projects: () => [project("default", "Default"), shop],
      list_bots: () => [bot("coder", "claude"), bot("helper", "codex", null, "default")],
      list_sessions: () => [],
      list_bot_threads: () => [],
      get_paused: () => false,
      usage_limits: () => [],
      detect_providers: () => [],
      list_skills: () => [],
      list_tasks: () => [],
      session_activity: () => [],
      session_glances: () => [],
      list_workflows: () => [workflow("build", "Build a feature"), workflow("chores", "Chores", "default")],
      project_overview: () => ({ deliveries: [], earlier: [], needs_you: [], waiting: [] }),
      list_work_items: ({ projectId }: { projectId?: string }) => (projectId === "shop" ? [checkTask] : []),
    });
  });
  const projectRow = (name: string) =>
    [...host.querySelectorAll<HTMLElement>(".project-list li")].find(
      (li) => li.querySelector("strong")?.textContent === name,
    )!;
  async function openDeliverySetup(shown = "default") {
    await interact(async () => (dispose = mountView(host, () => <App />)));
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
    expect([...select("Writes the code").options].map((o) => o.textContent)).toEqual(["No bot", "Coder"]);
    expect(job("Writes the code").company).toBe("Anthropic");
    expect(maybeControl("Build a feature")).toBeDefined();
    expect(maybeControl("Chores")).toBeUndefined();
    await click(button("Back to projects"));
    expect(host.querySelector("h1")?.textContent).toBe("Manage projects");
  });

  it("shows a bot's new model once Save kept it, as the app has the bot", async () => {
    await openDeliverySetup();
    await type(job("Writes the code").model!, "claude-opus-4-5");
    await click(button("Save"));
    expect(botSaves().map(({ projectId, botId, input }) => [projectId, botId, input.model])).toEqual([
      ["shop", "coder", "claude-opus-4-5"],
    ]);
    expect(saves()).toHaveLength(1);
    expect(job("Writes the code").model?.value).toBe("claude-opus-4-5");
    expect(button("Check setup").disabled).toBe(false);
  });

  it.each(["default", "shop"])("opens the check task on its project's board, from project %s", async (shown) => {
    current = view(saved, { check: checked("checking", [item("repository", "passed")]) });
    await openDeliverySetup(shown);
    await click(button("Open the check task"));
    expect(host.querySelector<HTMLSelectElement>('select[aria-label="Project"]')?.value).toBe("shop");
    expect(host.querySelector(".drawer-title")?.textContent).toBe("Check delivery setup");
  });
});
