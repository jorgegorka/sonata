import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  projectApi,
  type BotView,
  type DeliverySettings,
  type DeliveryView,
  type ProviderStatus,
  type Workflow,
} from "../api";
import i18n from "./i18n";
import { ProjectContext } from "./context";
import { createProjectStore } from "./stores";
import BotForm from "./BotForm";
import { EFFORT_SETTLE_MS } from "./useEffortLevels";

const bridge = vi.hoisted(() => ({
  calls: [] as [string, any][],
  answers: {} as Record<string, (args: any) => unknown>,
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (name: string, args: unknown) => {
    bridge.calls.push([name, args]);
    return bridge.answers[name]?.(args) ?? null;
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: vi.fn(), open: vi.fn() }));

const bot = (id: string, provider: BotView["provider"]): BotView => ({
  id,
  project_id: "shop",
  handle: id,
  display_name: id[0].toUpperCase() + id.slice(1),
  color: "#2563eb",
  provider,
  model: null,
  instructions: "Do it.",
  config_version: 1,
  skill_ids: [],
  created_at: "t",
  updated_at: "t",
  status: "idle",
});
const found = (provider: ProviderStatus["provider"]): ProviderStatus => ({
  provider,
  path: `/bin/${provider}`,
  version: null,
  logged_in: null,
});
/** Write makes the change on @coder; Review checks it on @critic, at another AI company. */
const build: Workflow = {
  id: "build",
  project_id: "shop",
  name: "Build a feature",
  when_to_use: "",
  created_at: "t",
  updated_at: "t",
  def: {
    version: 2,
    start: "write",
    start_pos: null,
    done_pos: null,
    steps: [
      {
        id: "write",
        name: "Write",
        bot_id: "coder",
        instructions: "Write it.",
        arrows: [{ to: "review", outcome: null }],
        pos: null,
      },
      {
        id: "review",
        name: "Review",
        bot_id: "critic",
        instructions: "Check it.",
        arrows: [],
        pos: null,
        independent_of: ["write"],
      },
    ],
  },
};
const settings: DeliverySettings = {
  repository: "/code/shop",
  base_branch: "main",
  separate_copies: true,
  workflows: [],
  test_command: "",
  test_environment: "",
  browser_qa: false,
  roles: { writer: "coder", reviewer: "critic", qa: null },
};
const view: DeliveryView = {
  settings,
  problems: [],
  copies: 0,
  check: { status: "not_checked", checked_at: null, items: [], task_id: null },
};

const bots = [bot("coder", "claude"), bot("critic", "codex")];
const onSaved = vi.fn(),
  onError = vi.fn();
let dispose: () => void, host: HTMLElement;
const calls = (name: string) => bridge.calls.filter(([command]) => command === name).map(([, args]) => args);
const warnings = () => [...host.querySelectorAll('[role="status"]')].map((node) => node.textContent);
const save = () => [...host.querySelectorAll("button")].find((b) => b.textContent === "Save changes")!;
const render = (editing?: BotView) =>
  interact(
    async () =>
      (dispose = mountView(host, () => (
        <ProjectContext value={createProjectStore("shop", onError, projectApi("shop"))}>
          <BotForm
            bot={editing}
            bots={bots}
            providers={[found("claude"), found("codex")]}
            skills={[]}
            onSaved={onSaved}
            onError={onError}
          />
        </ProjectContext>
      ))),
  );
async function runOn(provider: string) {
  const select = host.querySelector("select")!;
  await interact(async () => {
    select.value = provider;
    select.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

beforeEach(async () => {
  await i18n.changeLanguage("en");
  bridge.calls = [];
  onSaved.mockReset();
  onError.mockReset();
  bridge.answers = {
    list_workflows: () => [build],
    get_delivery_settings: () => view,
    update_bot: ({ botId, input }: { botId: string; input: Partial<BotView> }) => ({
      ...bots.find((b) => b.id === botId),
      ...input,
    }),
  };
  host = document.createElement("div");
  document.body.append(host);
});
afterEach(async () => {
  await interact(async () => dispose());
  host.remove();
});

describe("the bot editor's AI company warnings", () => {
  it("advises when an edit would break a company rule, and saves anyway", async () => {
    await render(bots[1]);
    expect(calls("list_workflows")).toEqual([{ projectId: "shop" }]);
    expect(calls("get_delivery_settings")).toEqual([{ projectId: "shop" }]);
    expect(warnings()).toEqual([]);

    await runOn("claude");
    expect(warnings()).toEqual([
      "Build a feature: Review and Write would both use Anthropic. Runs go on; a check from another AI company catches more mistakes.",
      "Delivery setup: @coder writes the code and @critic checks it, and both would use Anthropic. Deliveries go on; a check from another AI company catches more mistakes.",
    ]);
    const shown = [...host.querySelectorAll('[role="status"]')];
    expect(
      shown.map((node) => node.className),
      "advice, not an error",
    ).toEqual(["warning-text", "warning-text"]);
    expect(host.querySelector(".error-text")).toBeNull();
    expect(save().disabled).toBe(false);

    await interact(async () => save().click());
    expect(calls("update_bot")).toEqual([
      {
        projectId: "shop",
        botId: "critic",
        input: {
          display_name: "Critic",
          color: "#2563eb",
          provider: "claude",
          model: null,
          effort: null,
          instructions: "Do it.",
          skill_ids: [],
        },
      },
    ]);
    expect(onSaved).toHaveBeenCalledOnce();
  });

  it("still saves, without warnings, when the workflows cannot be loaded", async () => {
    bridge.answers.list_workflows = () => {
      throw new Error("no workflows");
    };
    await render(bots[1]);
    await runOn("claude");
    expect(warnings()).toEqual([]);
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(save().disabled).toBe(false);

    await interact(async () => save().click());
    expect(calls("update_bot")).toHaveLength(1);
    expect(onSaved).toHaveBeenCalledOnce();
    expect(onError).not.toHaveBeenCalled();
  });

  it("loads nothing for a new bot, which no rule can name yet", async () => {
    await render();
    expect(calls("list_workflows")).toEqual([]);
    expect(calls("get_delivery_settings")).toEqual([]);
    expect(warnings()).toEqual([]);
  });
});

describe("the bot editor's effort", () => {
  const effort = () =>
    [...host.querySelectorAll("label")].find((l) => l.firstChild?.textContent === "Effort")?.querySelector("select");
  const choose = (select: HTMLSelectElement, value: string) =>
    interact(async () => {
      select.value = value;
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });

  const options = () => [...effort()!.options].map((o) => o.value);
  const model = () =>
    [...host.querySelectorAll("label")]
      .find((l) => l.firstChild?.textContent === "Model (optional)")!
      .querySelector("input")!;
  async function typeModel(value: string) {
    await interact(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(model(), value);
      model().dispatchEvent(new Event("input", { bubbles: true }));
    });
  }
  const settle = () =>
    interact(async () => {
      await vi.advanceTimersByTimeAsync(EFFORT_SETTLE_MS);
    });

  it("offers Default, which follows the tool's own settings, and the levels the tool's CLI takes", async () => {
    await render({ ...bots[1], effort: "xhigh" });
    expect([...effort()!.options].map((o) => [o.value, o.textContent])).toEqual([
      ["", "Default"],
      ["low", "low"],
      ["medium", "medium"],
      ["high", "high"],
      ["xhigh", "xhigh"],
      ["max", "max"],
      ["ultra", "ultra"],
    ]);
    expect(effort()!.value).toBe("xhigh");
    expect(host.textContent).toContain("Default follows Codex's own settings on this computer.");
  });

  describe("as the engine reads them from the tool's own list of models", () => {
    beforeEach(() => {
      vi.useFakeTimers();
    });
    afterEach(() => {
      vi.useRealTimers();
    });

    it("offers the levels the tool and model take, read again once the model text settles", async () => {
      bridge.answers.effort_levels = ({ provider, model }: { provider: string; model: string | null }) =>
        provider === "grok"
          ? ["low", "medium", "high"]
          : model === "gpt-6-luna"
            ? ["low", "medium", "high", "xhigh", "max"]
            : ["low", "medium", "high", "xhigh", "max", "ultra"];
      await render({ ...bots[1], model: "gpt-6-luna", effort: "high" });
      await settle();
      expect(calls("effort_levels")).toEqual([{ projectId: "shop", provider: "codex", model: "gpt-6-luna" }]);
      expect(options()).toEqual(["", "low", "medium", "high", "xhigh", "max"]);
      expect(effort()!.value).toBe("high");

      await typeModel("gpt-6-ast");
      await interact(async () => {
        await vi.advanceTimersByTimeAsync(100);
      });
      await typeModel(" gpt-6-astra ");
      await interact(async () => {
        await vi.advanceTimersByTimeAsync(EFFORT_SETTLE_MS - 1);
      });
      expect(calls("effort_levels"), "not while the model is typed").toHaveLength(1);
      await settle();
      expect(calls("effort_levels").slice(1)).toEqual([{ projectId: "shop", provider: "codex", model: "gpt-6-astra" }]);
      expect(options()).toContain("ultra");

      await typeModel("");
      await settle();
      expect(calls("effort_levels").slice(-1), "none: the tool's default model").toEqual([
        { projectId: "shop", provider: "codex", model: null },
      ]);
      await runOn("grok");
      expect(options(), "the new tool's own levels until the engine answers").toEqual([
        "",
        "low",
        "medium",
        "high",
        "xhigh",
      ]);
      await settle();
      expect(options()).toEqual(["", "low", "medium", "high"]);
      await runOn("opencode");
      await settle();
      expect(
        calls("effort_levels").filter((c) => c.provider === "opencode"),
        "a tool with no effort setting is not asked",
      ).toEqual([]);
    });

    it("keeps showing an effort the model doesn't take, so the save can say so", async () => {
      bridge.answers.effort_levels = () => ["low", "medium", "high", "xhigh", "max"];
      bridge.answers.update_bot = () => {
        throw {
          code: "effortUnknown",
          params: {
            provider: "codex",
            model: "gpt-6-luna",
            context: "model",
            effort: "ultra",
            levels: "low, medium, high, xhigh, max",
          },
        };
      };
      await render({ ...bots[1], model: "gpt-6-luna", effort: "ultra" });
      await settle();
      expect(options()).toEqual(["", "low", "medium", "high", "xhigh", "max", "ultra"]);
      expect(effort()!.value).toBe("ultra");
      await interact(async () => save().click());
      expect(host.querySelector(".error")?.textContent).toBe(
        "gpt-6-luna has no effort level ultra. Choose one of low, medium, high, xhigh, max, or Default.",
      );
    });

    it("offers the tool's fixed levels when the engine can't say", async () => {
      bridge.answers.effort_levels = () => {
        throw { code: "internal", params: {} };
      };
      await render({ ...bots[1], model: "gpt-6-luna", effort: "max" });
      await settle();
      expect(calls("effort_levels")).toHaveLength(1);
      expect(options()).toEqual(["", "low", "medium", "high", "xhigh", "max", "ultra"]);
      expect(effort()!.value).toBe("max");
    });
  });

  it("keeps an effort the new tool takes, puts one it doesn't back to Default, and shows none for OpenCode", async () => {
    await render({ ...bots[1], effort: "max" });
    await runOn("claude");
    expect(effort()!.value).toBe("max");
    await runOn("grok");
    expect(effort()!.value).toBe("");
    await choose(effort()!, "low");
    await runOn("opencode");
    expect(effort(), "OpenCode has no effort setting").toBeUndefined();
    await runOn("codex");
    expect(effort()!.value).toBe("");
    await choose(effort()!, "high");
    await interact(async () => save().click());
    expect(calls("update_bot")[0].input).toMatchObject({ provider: "codex", effort: "high" });
  });
});
