// @vitest-environment happy-dom
import { act, createElement, Fragment, type ComponentType, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { BotView, DeliveryRoles, NewWorkflow, Provider, Workflow, WorkflowStep } from "../api";
import i18n from "../i18n";
import WorkflowEditor from "./WorkflowEditor";
import { nodeTypes } from "./WorkflowMap";

/** `roles`: the bots the project's Delivery setup chose, or null before it is set up. */
const tauri = vi.hoisted(() => ({ invoked: [] as [string, unknown][], roles: null as DeliveryRoles | null }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args: { input?: NewWorkflow; workflowId?: string }) => {
    tauri.invoked.push([command, args]);
    if (command === "get_delivery_settings") {
      const settings = tauri.roles && {
        repository: "/code/shop",
        base_branch: "main",
        separate_copies: true,
        workflows: [],
        test_command: "",
        test_environment: "",
        browser_qa: false,
        roles: tauri.roles,
      };
      const check = { status: "not_checked", checked_at: null, items: [], task_id: null };
      return Promise.resolve({ settings, problems: [], check, copies: 0 });
    }
    const saved = { id: args.workflowId ?? "w-new", ...args.input, created_at: "t", updated_at: "t" };
    return Promise.resolve(saved);
  },
}));

type Props = Record<string, unknown>;
type Item = { id: string; type?: string; selected?: boolean; className?: string; data?: Props } & Props;
vi.mock("@xyflow/react", () => {
  function ReactFlow(props: Props) {
    const nodes = props.nodes as Item[];
    const edges = props.edges as Item[];
    const edgeTypes = (props.edgeTypes ?? {}) as Record<string, ComponentType<Props>>;
    const onNodesChange = props.onNodesChange as ((changes: Props[]) => void) | undefined;
    const onEdgesChange = props.onEdgesChange as ((changes: Props[]) => void) | undefined;
    const select = (id: string, change?: (changes: Props[]) => void) => () =>
      change?.([{ type: "select", id, selected: true }]);
    return createElement(
      "div",
      { className: "flow" },
      ...nodes.map((n) =>
        createElement(
          "button",
          {
            key: n.id,
            "data-node": n.id,
            "aria-pressed": n.selected ? "true" : "false",
            className: n.className,
            onClick: select(n.id, onNodesChange),
          },
          (n.data?.name as string) || n.id,
        ),
      ),
      ...edges.map((e) =>
        createElement(
          "div",
          { key: e.id },
          createElement(
            "button",
            {
              "data-edge": e.id,
              "aria-pressed": e.selected ? "true" : "false",
              className: e.className,
              onClick: select(e.id, onEdgesChange),
            },
            e.id,
          ),
          e.type && edgeTypes[e.type]
            ? createElement(edgeTypes[e.type], {
                ...e,
                selected: !!e.selected,
                sourceX: 0,
                sourceY: 0,
                targetX: 0,
                targetY: 0,
                sourcePosition: "bottom",
                targetPosition: "top",
              })
            : null,
        ),
      ),
    );
  }
  const none = () => null;
  return {
    ReactFlow,
    Handle: none,
    Background: none,
    Controls: none,
    BaseEdge: none,
    EdgeLabelRenderer: ({ children }: { children: ReactNode }) => createElement(Fragment, null, children),
    getSmoothStepPath: () => ["", 0, 0, 0, 0],
    Position: { Left: "left", Right: "right", Top: "top", Bottom: "bottom" },
    MarkerType: { Arrow: "arrow", ArrowClosed: "arrowclosed" },
  };
});

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const bot = (id: string, handle: string, provider: Provider = "claude", model: string | null = null): BotView => ({
  project_id: "default",
  id,
  handle,
  display_name: handle,
  color: "#2563eb",
  provider,
  model,
  instructions: "",
  config_version: 1,
  skill_ids: [],
  created_at: "t",
  updated_at: "t",
  status: "idle",
});
const bots = [
  bot("b-plan", "plan"),
  bot("b-feature", "feature"),
  bot("b-review", "review", "codex"),
  bot("b-any", "any", "cursor", "auto"),
];

const arrow = (to: string) => ({ to, outcome: null });
const shipIt: Workflow = { project_id: "default",
  id: "w1",
  name: "Ship it",
  when_to_use: "A change to ship.",
  def: {
    version: 1,
    start: "plan",
    steps: [
      { id: "plan", name: "Plan", bot_id: "b-plan", instructions: "Plan it.", arrows: [arrow("build")], pos: null },
      { id: "build", name: "Build", bot_id: "b-feature", instructions: "Build it.", arrows: [arrow("done")], pos: null },
    ],
    start_pos: null,
    done_pos: null,
  },
  created_at: "t",
  updated_at: "t",
};

/** A spec Review checks for up to 3 rounds on another AI company, then you approve; as the engine sends it. */
const reviewed: WorkflowStep = {
  id: "review",
  name: "Review",
  bot_id: "b-review",
  instructions: "Review it.",
  arrows: [
    { to: "approve", outcome: "passed" },
    { to: "write", outcome: "changes_needed" },
  ],
  pos: null,
  verdict: { evidence: "receipt" },
  review: { maker: "write", max_rounds: 3 },
  independent_of: ["write"],
};
const spec: Workflow = {
  project_id: "default",
  id: "w2",
  name: "Spec",
  when_to_use: "A spec to write.",
  def: {
    version: 2,
    start: "write",
    steps: [
      { id: "write", name: "Write", bot_id: "b-plan", instructions: "Write it.", arrows: [arrow("review")], pos: null },
      reviewed,
      {
        id: "approve",
        name: "Approve",
        bot_id: "",
        instructions: "Scope and R-IDs.",
        arrows: [
          { to: "done", outcome: "approved" },
          { to: "write", outcome: "changes_requested" },
        ],
        pos: null,
        kind: "approval",
      },
    ],
    start_pos: null,
    done_pos: null,
  },
  created_at: "t",
  updated_at: "t",
};
/** Write, then Review: neither reviews nor approves anything yet. */
const plain: Workflow = {
  ...spec,
  id: "w3",
  def: {
    ...spec.def,
    version: 1,
    steps: [
      spec.def.steps[0],
      { id: "review", name: "Review", bot_id: "b-plan", instructions: "Review it.", arrows: [arrow("done")], pos: null },
    ],
  },
};

const handlers = { onSaved: vi.fn(), onCancel: vi.fn() };

let root: Root;
let host: HTMLElement;

async function mount(workflow: Workflow | null, otherNames: string[] = []) {
  await act(async () =>
    root.render(<WorkflowEditor workflow={workflow} bots={bots} otherNames={otherNames} {...handlers} />),
  );
}

const button = (text: string) => {
  const found = [...host.querySelectorAll("button")].find(
    (b) => b.textContent === text || b.getAttribute("aria-label") === text,
  );
  expect(found, text).toBeDefined();
  return found!;
};
const node = (id: string) => host.querySelector<HTMLButtonElement>(`[data-node="${id}"]`);
const labelled = (label: string) =>
  [...host.querySelectorAll("label")].find((l) => l.textContent?.startsWith(label));
const panel = () => host.querySelector<HTMLElement>(".wf-panel")!;
/** The amber advice under the selected step's checks, and in the list under the toolbar. */
const panelAdvice = () => [...panel().querySelectorAll(".warning-text")].map((p) => p.textContent);
const listedAdvice = () => [...host.querySelectorAll(".wf-problems .warning-text")].map((li) => li.textContent);
const edgeLabels = () => [...host.querySelectorAll(".wf-edge-label")].map((l) => l.textContent);
const options = (select: HTMLSelectElement) => [...select.options].map((o) => [o.value, o.textContent]);
const edge = (id: string) => host.querySelector<HTMLButtonElement>(`[data-edge="${id}"]`);
const field = <T extends HTMLElement>(label: string) => {
  const found = [...host.querySelectorAll("label")].find((l) => l.textContent?.startsWith(label));
  expect(found, label).toBeDefined();
  return found!.querySelector<T>("input, select, textarea")!;
};
const click = (el: Element) => act(async () => void el.dispatchEvent(new MouseEvent("click", { bubbles: true })));
const type = (el: HTMLInputElement | HTMLTextAreaElement, text: string) =>
  act(async () => {
    const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, text);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
const choose = (el: HTMLSelectElement, value: string) =>
  act(async () => {
    el.value = value;
    el.dispatchEvent(new Event("change", { bubbles: true }));
  });
const press = (key: string, target: EventTarget = document.body) =>
  act(async () => void target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })));
const saved = (command: string) => {
  const call = tauri.invoked.find(([name]) => name === command);
  expect(call, command).toBeDefined();
  return (call![1] as { input: NewWorkflow }).input;
};

describe("the workflow editor", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  beforeEach(() => {
    for (const handler of Object.values(handlers)) handler.mockReset();
    tauri.invoked = [];
    tauri.roles = null;
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("+ Step adds a box and selects it", async () => {
    await mount(null);
    expect(host.querySelectorAll("[data-node]")).toHaveLength(2);
    await click(button("+ Step"));
    expect(node("s1")?.textContent).toBe("Step 1");
    expect(node("s1")?.getAttribute("aria-pressed")).toBe("true");
    expect(field<HTMLInputElement>("Step name").value).toBe("Step 1");
    expect(edge("start:0")).not.toBeNull();

    await click(button("+ Step"));
    expect(node("s2")?.getAttribute("aria-pressed")).toBe("true");
    expect(node("s1")?.getAttribute("aria-pressed")).toBe("false");
    expect(field<HTMLInputElement>("Step name").value).toBe("Step 2");
  });

  it("a new step has no bot until one is picked", async () => {
    await mount(null);
    await type(field<HTMLInputElement>("Name"), "Small job");
    await click(button("+ Step"));
    await type(field<HTMLTextAreaElement>("Instructions"), "Do the work.");
    expect(field<HTMLSelectElement>("Bot").value).toBe("");
    expect(host.textContent).toContain("Step Step 1 has no bot.");
    expect(node("s1")?.classList.contains("wf-problem")).toBe(true);
    expect(button("Save").disabled).toBe(true);

    await choose(field<HTMLSelectElement>("Bot"), "b-feature");
    expect(host.textContent).not.toContain("has no bot");
    expect(button("Save").disabled).toBe(false);
  });

  it("editing the side panel changes the saved definition", async () => {
    await mount(shipIt);
    await click(node("plan")!);
    await type(field<HTMLInputElement>("Step name"), "Plan it");
    await choose(field<HTMLSelectElement>("Bot"), "b-feature");
    await type(field<HTMLTextAreaElement>("Instructions"), "Plan it with care.");
    expect(node("plan")?.textContent).toBe("Plan it");
    await click(button("Save"));

    const input = saved("update_workflow");
    expect(tauri.invoked.find(([name]) => name === "update_workflow")![1]).toMatchObject({ workflowId: "w1" });
    expect(input.def.steps[0]).toMatchObject({
      id: "plan",
      name: "Plan it",
      bot_id: "b-feature",
      instructions: "Plan it with care.",
    });
    expect(input.def.start_pos).not.toBeNull();
    expect(input.def.steps.every((s) => s.pos !== null)).toBe(true);
    expect(handlers.onSaved).toHaveBeenCalledTimes(1);
  });

  it("Save is disabled with an empty name", async () => {
    await mount(null);
    await click(button("+ Step"));
    await choose(field<HTMLSelectElement>("Bot"), "b-plan");
    await type(field<HTMLTextAreaElement>("Instructions"), "Do the work.");
    expect(button("Save").disabled).toBe(true);
    expect(host.textContent).toContain("Give the workflow a name.");

    await type(field<HTMLInputElement>("Name"), "Small job");
    expect(button("Save").disabled).toBe(false);
    expect(host.textContent).not.toContain("Give the workflow a name.");
    await type(field<HTMLInputElement>("Name"), "   ");
    expect(button("Save").disabled).toBe(true);
  });

  it("Save calls api.createWorkflow with the definition, then onSaved", async () => {
    await mount(null);
    await type(field<HTMLInputElement>("Name"), "  Small job ");
    await type(field<HTMLInputElement>("When to use"), "A quick change.");
    await click(button("+ Step"));
    await choose(field<HTMLSelectElement>("Bot"), "b-plan");
    await type(field<HTMLTextAreaElement>("Instructions"), "Do the work.");
    await click(button("Save"));

    expect(tauri.invoked.map(([name]) => name).filter((name) => name !== "get_delivery_settings")).toEqual([
      "create_workflow",
    ]);
    const input = saved("create_workflow");
    expect(input.name).toBe("Small job");
    expect(input.when_to_use).toBe("A quick change.");
    expect(input.def.start).toBe("s1");
    expect(input.def.steps).toEqual([
      {
        id: "s1",
        name: "Step 1",
        bot_id: "b-plan",
        instructions: "Do the work.",
        arrows: [],
        pos: expect.objectContaining({ x: expect.any(Number), y: expect.any(Number) }),
      },
    ]);
    const first = input.def.steps[0].pos!;
    expect(first.y).toBeGreaterThan(input.def.start_pos!.y + 48);
    expect(input.def.done_pos!.y).toBeGreaterThan(first.y + 64);
    expect(handlers.onSaved).toHaveBeenCalledWith(expect.objectContaining({ id: "w-new", name: "Small job" }));
  });

  it("lists the problems and outlines the boxes and arrows they concern", async () => {
    await mount(shipIt, ["ship IT"]);
    expect(button("Save").disabled).toBe(true);
    expect(host.textContent).toContain("There is already a workflow named Ship it.");

    await click(node("build")!);
    await type(field<HTMLTextAreaElement>("Instructions"), " ");
    expect(host.textContent).toContain("Write instructions for step Build.");
    expect(node("build")?.classList.contains("wf-problem")).toBe(true);
    expect(node("plan")?.classList.contains("wf-problem")).toBe(false);
    expect(edge("plan:0")?.classList.contains("wf-problem")).toBe(false);
  });

  it("outlines the arrows of a step with several arrows until each is named", async () => {
    const [plan, build] = shipIt.def.steps;
    const forked = { ...plan, arrows: [arrow("build"), arrow("done")] };
    await mount({ ...shipIt, def: { ...shipIt.def, steps: [forked, build] } });
    expect(host.textContent).toContain("When step Plan has several arrows, name each one.");
    expect(edge("plan:0")?.classList.contains("wf-problem")).toBe(true);
    expect(edge("plan:1")?.classList.contains("wf-problem")).toBe(true);
    expect(edge("build:0")?.classList.contains("wf-problem")).toBe(false);

    await click(edge("plan:0")!);
    await type(host.querySelector<HTMLInputElement>(".wf-edge-label input")!, "build it");
    await click(edge("plan:1")!);
    await type(host.querySelector<HTMLInputElement>(".wf-edge-label input")!, "nothing to do");
    expect(edge("plan:0")?.classList.contains("wf-problem")).toBe(false);
    expect(edge("plan:1")?.classList.contains("wf-problem")).toBe(false);
    expect(button("Save").disabled).toBe(false);
  });

  it("a selected arrow takes its outcome inline", async () => {
    await mount(shipIt);
    expect(host.querySelector(".wf-edge-label input")).toBeNull();
    await click(edge("plan:0")!);
    const outcome = host.querySelector<HTMLInputElement>(".wf-edge-label input")!;
    expect(outcome).not.toBeNull();
    await type(outcome, "planned");
    await click(button("Save"));
    expect(saved("update_workflow").def.steps[0].arrows).toEqual([{ to: "build", outcome: "planned" }]);
  });

  it("You approve clears the bot and the checks, and labels or adds both arrows", async () => {
    await mount(shipIt);
    await click(node("build")!);
    expect(field<HTMLInputElement>("A bot").checked).toBe(true);
    await click(field<HTMLInputElement>("You approve"));
    expect(field<HTMLInputElement>("You approve").checked).toBe(true);
    expect(labelled("Bot")).toBeUndefined();
    expect(labelled("Reports a verdict")).toBeUndefined();
    expect(labelled("Instructions")).toBeUndefined();
    expect(field<HTMLTextAreaElement>("What to check (optional)").value).toBe("Build it.");
    expect(panel().textContent).toContain("waits for you in Needs you");
    expect(edgeLabels()).toEqual(["Approved", "Changes requested"]);
    expect(button("Save").disabled).toBe(false);
    await click(button("Save"));

    expect(saved("update_workflow").def.steps[1]).toEqual({
      id: "build",
      name: "Build",
      bot_id: "",
      instructions: "Build it.",
      arrows: [
        { to: "done", outcome: "approved" },
        { to: "plan", outcome: "changes_requested" },
      ],
      pos: expect.objectContaining({ x: expect.any(Number) }),
      kind: "approval",
    });
  });

  it("the canvas shows a person on an approval step", async () => {
    const step = nodeTypes.step as unknown as ComponentType<Props>;
    const data = { name: "Approve", handle: "", color: "", problem: false, approval: true };
    await act(async () => root.render(createElement(step, { data })));
    expect(host.querySelector("svg")).not.toBeNull();
    expect(host.textContent).toBe("ApproveYou approve");
    await act(async () => root.render(createElement(step, { data: { ...data, handle: "plan", approval: false } })));
    expect(host.querySelector("svg")).toBeNull();
    expect(host.textContent).toBe("Approve@plan");
  });

  it("Reviews another step adds the loop arrow, labels Passed and turns on the verdict and the other company", async () => {
    await mount(plain);
    await click(node("review")!);
    expect(options(field<HTMLSelectElement>("Reviews another step"))).toEqual([
      ["", "—"],
      ["write", "Write"],
    ]);
    expect(labelled("Rounds before asking you")).toBeUndefined();
    await choose(field<HTMLSelectElement>("Reviews another step"), "write");

    expect(field<HTMLInputElement>("Reports a verdict").checked).toBe(true);
    expect(field<HTMLInputElement>("Reports a verdict").disabled).toBe(true);
    expect(field<HTMLInputElement>("Write").checked).toBe(true);
    expect(edgeLabels()).toEqual(["Passed", "Changes needed"]);
    expect(field<HTMLSelectElement>("Rounds before asking you").value).toBe("3");
    expect(options(field<HTMLSelectElement>("Rounds before asking you")).map(([v]) => v)).toEqual([
      "1",
      "2",
      "3",
      "4",
      "5",
    ]);
    await choose(field<HTMLSelectElement>("Rounds before asking you"), "5");
    await choose(field<HTMLSelectElement>("Bot"), "b-review");
    await click(button("Save"));

    expect(saved("update_workflow").def.steps[1]).toEqual({
      id: "review",
      name: "Review",
      bot_id: "b-review",
      instructions: "Review it.",
      arrows: [
        { to: "done", outcome: "passed" },
        { to: "write", outcome: "changes_needed" },
      ],
      pos: expect.objectContaining({ x: expect.any(Number) }),
      verdict: { evidence: "none" },
      review: { maker: "write", max_rounds: 5 },
      independent_of: ["write"],
    });
  });

  /** Spec, whose review may suggest lessons. */
  const keeping: Workflow = {
    ...spec,
    def: {
      ...spec.def,
      steps: spec.def.steps.map((s) => (s.id === "review" ? { ...s, review: { maker: "write", max_rounds: 3, lessons: true } } : s)),
    },
  };
  const lessons = "The reviewer may suggest lessons for later work";

  it("keeps a loop's lessons when its rounds change", async () => {
    await mount(keeping);
    await click(node("review")!);
    await choose(field<HTMLSelectElement>("Rounds before asking you"), "5");
    await click(button("Save"));
    expect(saved("update_workflow").def.steps[1].review).toStrictEqual({ maker: "write", max_rounds: 5, lessons: true });
  });

  it("lets a review loop's reviewer suggest lessons", async () => {
    await mount(plain);
    await click(node("review")!);
    expect(labelled(lessons)).toBeUndefined();
    await choose(field<HTMLSelectElement>("Reviews another step"), "write");
    expect(field<HTMLInputElement>(lessons).checked).toBe(false);
    await click(field<HTMLInputElement>(lessons));
    await choose(field<HTMLSelectElement>("Rounds before asking you"), "2");
    await choose(field<HTMLSelectElement>("Bot"), "b-review");
    await click(button("Save"));
    expect(saved("update_workflow").def.steps[1].review).toStrictEqual({ maker: "write", max_rounds: 2, lessons: true });
  });

  it("saves a loop whose lessons are turned off again without the field, as before", async () => {
    await mount(keeping);
    await click(node("review")!);
    expect(field<HTMLInputElement>(lessons).checked).toBe(true);
    await click(field<HTMLInputElement>(lessons));
    await click(button("Save"));
    expect(saved("update_workflow").def.steps[1].review).toStrictEqual({ maker: "write", max_rounds: 3 });
  });

  it("Reports a verdict can ask for test evidence", async () => {
    await mount(plain);
    await click(node("review")!);
    expect(labelled("Requires test evidence")).toBeUndefined();
    await click(field<HTMLInputElement>("Reports a verdict"));
    await click(field<HTMLInputElement>("Requires test evidence"));
    await click(button("Save"));
    expect(saved("update_workflow").def.steps[1].verdict).toEqual({ evidence: "receipt" });
  });

  it("a step with test evidence can be asked to check every requirement you approved", async () => {
    await mount(plain);
    await click(node("review")!);
    await click(field<HTMLInputElement>("Reports a verdict"));
    expect(labelled("Must check every requirement you approved")).toBeUndefined();
    const covers = () => field<HTMLInputElement>("Must check every requirement you approved");
    await click(field<HTMLInputElement>("Requires test evidence"));
    expect(covers().checked).toBe(false);
    await click(covers());
    expect(covers().checked).toBe(true);
    await click(field<HTMLInputElement>("Requires test evidence"));
    expect(labelled("Must check every requirement you approved"), "it needs the evidence").toBeUndefined();
    await click(field<HTMLInputElement>("Requires test evidence"));
    expect(covers().checked, "dropped with the evidence").toBe(false);
    await click(covers());
    await click(button("Save"));
    expect(saved("update_workflow").def.steps[1].verdict).toEqual({ evidence: "receipt", covers_approved: true });
  });

  it("keeps the proof a step gives of a defect while its evidence boxes change", async () => {
    const proving: Workflow = { ...plain, def: { ...plain.def, steps: plain.def.steps.map((s) =>
      s.id === "review" ? { ...s, verdict: { evidence: "receipt" as const, proves: "passes_after" as const } } : s) } };
    await mount(proving);
    await click(node("review")!);
    await click(field<HTMLInputElement>("Must check every requirement you approved"));
    await click(field<HTMLInputElement>("Must check every requirement you approved"));
    await click(field<HTMLInputElement>("Requires test evidence"));
    await click(field<HTMLInputElement>("Requires test evidence"));
    await click(button("Save"));
    expect(saved("update_workflow").def.steps[1].verdict).toEqual({ evidence: "receipt", proves: "passes_after" });
  });

  it("advises inline when both steps use the same AI company, or one is unknown, and still saves", async () => {
    await mount(plain);
    await click(node("review")!);
    expect(panel().textContent).toContain("AI company: Anthropic");
    await choose(field<HTMLSelectElement>("Reviews another step"), "write");
    const same = "Review and Write both use Anthropic. The workflow runs either way";
    expect(labelled("Write")?.textContent).toContain("AI company: Anthropic");
    expect(panelAdvice()).toEqual([expect.stringContaining(same)]);
    expect(listedAdvice()).toEqual([expect.stringContaining(same)]);
    expect(host.querySelector(".error-text")).toBeNull();
    expect(node("review")?.className).toBe("wf-advice");
    expect(button("Save").disabled).toBe(false);

    await choose(field<HTMLSelectElement>("Bot"), "b-review");
    expect(panel().textContent).toContain("AI company: OpenAI");
    expect(host.textContent).not.toContain(same);
    expect(host.querySelector(".warning-text")).toBeNull();
    expect(node("review")?.className).toBe("");
    expect(button("Save").disabled).toBe(false);

    await choose(field<HTMLSelectElement>("Bot"), "b-any");
    expect(panel().textContent).toContain("AI company: unknown");
    const unknown = "Sonata can't tell which AI company @any uses (step Review), so it can't tell whether this check";
    expect(panelAdvice()).toEqual([expect.stringContaining(unknown)]);
    expect(button("Save").disabled).toBe(false);
    await click(button("Save"));
    expect(saved("update_workflow").def.steps[1]).toMatchObject({ bot_id: "b-any", independent_of: ["write"] });
    expect(handlers.onSaved).toHaveBeenCalledTimes(1);

    await click(field<HTMLInputElement>("Write"));
    expect(host.textContent).not.toContain("Sonata can't tell");
    expect(host.querySelector(".warning-text")).toBeNull();
  });

  it("saves a workflow whose only issue is advice on its AI companies", async () => {
    // Write and Review both run on Anthropic, and Review should differ from Write: a team with one AI company.
    const oneCompany: Workflow = { ...spec, def: { ...spec.def, steps: spec.def.steps.map((s) =>
      s.id === "review" ? { ...s, bot_id: "b-feature" } : s) } };
    await mount(oneCompany);
    expect(listedAdvice()).toEqual([
      "Review and Write both use Anthropic. The workflow runs either way, but a check from another AI company catches more mistakes: if you have a bot from another company, choose it for one of them.",
    ]);
    expect(host.querySelector(".wf-problems .error-text")).toBeNull();
    expect(node("review")?.className).toBe("wf-advice");
    expect(node("write")?.className).toBe("");
    expect(button("Save").disabled).toBe(false);

    await click(button("Save"));
    expect(tauri.invoked.map(([name]) => name).filter((name) => name !== "get_delivery_settings")).toEqual([
      "update_workflow",
    ]);
    expect(saved("update_workflow").def.steps[1]).toMatchObject({ id: "review", bot_id: "b-feature", independent_of: ["write"] });
    expect(handlers.onSaved).toHaveBeenCalledWith(expect.objectContaining({ id: "w2" }));
  });

  it("lists advice after the problems, which alone keep Save off", async () => {
    const both: Workflow = { ...spec, def: { ...spec.def, steps: spec.def.steps.map((s) =>
      s.id === "review" ? { ...s, bot_id: "b-feature", instructions: " " } : s) } };
    await mount(both);
    const items = [...host.querySelectorAll(".wf-problems li")].map((li) => [li.className, li.textContent]);
    expect(items).toEqual([
      ["error-text", "Write instructions for step Review."],
      ["warning-text", expect.stringContaining("Review and Write both use Anthropic.")],
    ]);
    expect(node("review")?.className, "a problem outlines the step as a problem").toBe("wf-problem");
    expect(button("Save").disabled).toBe(true);
  });

  it("verdict and approval arrows take a word from a list instead of free text", async () => {
    await mount(spec);
    await click(edge("review:0")!);
    expect(host.querySelector(".wf-edge-label input")).toBeNull();
    expect(panel().textContent).toContain("This step reports a verdict.");
    expect(options(field<HTMLSelectElement>("Arrow for"))).toEqual([
      ["passed", "Passed"],
      ["changes_needed", "Changes needed"],
      ["blocked", "Blocked"],
      ["failed", "Failed"],
    ]);
    await choose(field<HTMLSelectElement>("Arrow for"), "blocked");
    expect(edgeLabels()[0]).toBe("Blocked");

    await click(edge("approve:1")!);
    expect(panel().textContent).toContain("This step is your approval.");
    expect(field<HTMLSelectElement>("Arrow for").value).toBe("changes_requested");
    expect(options(field<HTMLSelectElement>("Arrow for"))).toEqual([
      ["approved", "Approved"],
      ["changes_requested", "Changes requested"],
    ]);

    await click(edge("write:0")!);
    expect(labelled("Arrow for")).toBeUndefined();
    expect(host.querySelector(".wf-edge-label input")).not.toBeNull();
  });

  it("an arrow with another word shows it until a word from the list is picked", async () => {
    const odd = { ...reviewed, arrows: [{ to: "approve", outcome: "ok" }, reviewed.arrows[1]] };
    await mount({ ...spec, def: { ...spec.def, steps: [spec.def.steps[0], odd, spec.def.steps[2]] } });
    expect(host.textContent).toContain("The arrow ok of step Review must be Passed, Changes needed, Blocked or Failed");
    expect(edge("review:0")?.classList.contains("wf-problem")).toBe(true);
    await click(edge("review:0")!);
    expect(field<HTMLSelectElement>("Arrow for").value).toBe("ok");
    await choose(field<HTMLSelectElement>("Arrow for"), "passed");
    expect(button("Save").disabled).toBe(false);
  });

  it("shows the arrow words in the user's language", async () => {
    try {
      await act(async () => void (await i18n.changeLanguage("es")));
      await mount(spec);
      expect(edgeLabels()).toEqual(["Correcto", "Requiere cambios", "Aprobado", "Cambios solicitados"]);
    } finally {
      await act(async () => void (await i18n.changeLanguage("en")));
    }
  });

  it("a gated workflow comes back unchanged after an unrelated edit", async () => {
    await mount(spec);
    await type(field<HTMLInputElement>("Name"), "Spec it");
    await click(node("write")!);
    await type(field<HTMLTextAreaElement>("Instructions"), "Write it well.");
    await click(button("Tidy up"));
    await click(button("Save"));

    const input = saved("update_workflow");
    expect(input.name).toBe("Spec it");
    const unplaced = input.def.steps.map((s) => ({ ...s, pos: null }));
    expect(unplaced).toStrictEqual([
      { ...spec.def.steps[0], instructions: "Write it well." },
      spec.def.steps[1],
      spec.def.steps[2],
    ]);
    expect(input.def.version).toBe(2);
  });

  it("a step whose checks are turned off again saves today's shape", async () => {
    await mount(plain);
    await click(node("review")!);
    await choose(field<HTMLSelectElement>("Reviews another step"), "write");
    await choose(field<HTMLSelectElement>("Reviews another step"), "");
    await click(field<HTMLInputElement>("Write"));
    await click(field<HTMLInputElement>("Reports a verdict"));
    await click(field<HTMLInputElement>("You approve"));
    await click(field<HTMLInputElement>("A bot"));
    await choose(field<HTMLSelectElement>("Bot"), "b-plan");
    await type(field<HTMLTextAreaElement>("Instructions"), "Review it.");
    await click(button("Save"));

    const steps = saved("update_workflow").def.steps;
    expect(steps.map((s) => Object.keys(s).sort())).toEqual([
      ["arrows", "bot_id", "id", "instructions", "name", "pos"],
      ["arrows", "bot_id", "id", "instructions", "name", "pos"],
    ]);
  });

  it("offers the Delivery roles, and a role step shows the bot chosen for it", async () => {
    tauri.roles = { writer: "b-plan", reviewer: null, qa: null };
    await mount(shipIt);
    expect(tauri.invoked.map(([name]) => name)).toContain("get_delivery_settings");
    await click(node("build")!);
    const select = field<HTMLSelectElement>("Bot");
    expect([...select.querySelectorAll("optgroup")].map((g) => g.label)).toEqual(["Delivery roles"]);
    expect(options(select).slice(-3)).toEqual([
      ["role:writer", "The bot that writes the code"],
      ["role:reviewer", "The bot that reviews the code"],
      ["role:qa", "The bot that tests the result"],
    ]);

    await choose(select, "role:writer");
    expect(field<HTMLSelectElement>("Bot").value).toBe("role:writer");
    expect(panel().textContent).toContain("Now @plan");
    expect(panel().textContent).toContain("AI company: Anthropic");
    await choose(field<HTMLSelectElement>("Bot"), "role:qa");
    expect(panel().textContent).toContain("No bot chosen in Delivery setup yet");
    expect(panel().textContent).not.toContain("Now @");
    expect(host.textContent).not.toContain("has no bot");
    expect(button("Save").disabled).toBe(false);
    await click(button("Save"));

    expect(saved("update_workflow").def.steps[1]).toEqual({
      id: "build",
      name: "Build",
      bot_id: "",
      role: "qa",
      instructions: "Build it.",
      arrows: [arrow("done")],
      pos: expect.objectContaining({ x: expect.any(Number) }),
    });
  });

  it("a role step goes back to a bot, or to your approval, without its role", async () => {
    await mount(shipIt);
    await click(node("plan")!);
    await choose(field<HTMLSelectElement>("Bot"), "role:writer");
    await choose(field<HTMLSelectElement>("Bot"), "b-feature");
    await click(node("build")!);
    await choose(field<HTMLSelectElement>("Bot"), "role:writer");
    await click(field<HTMLInputElement>("You approve"));
    await click(button("Save"));

    const [plan, build] = saved("update_workflow").def.steps;
    expect(plan).toMatchObject({ bot_id: "b-feature" });
    expect(plan).not.toHaveProperty("role");
    expect(build).toMatchObject({ bot_id: "", kind: "approval" });
    expect(build).not.toHaveProperty("role");
  });

  it("advises on a role step's AI company with the bot chosen for its role, and still saves", async () => {
    tauri.roles = { writer: "b-review", reviewer: null, qa: null };
    await mount(spec);
    await click(node("write")!);
    await choose(field<HTMLSelectElement>("Bot"), "role:writer");
    expect(panel().textContent).toContain("Now @review");
    expect(listedAdvice()).toEqual([expect.stringContaining("Review and Write both use OpenAI. The workflow runs either way")]);
    expect(node("review")?.className).toBe("wf-advice");
    expect(host.querySelector(".error-text")).toBeNull();
    expect(button("Save").disabled).toBe(false);
    await click(button("Save"));
    expect(saved("update_workflow").def.steps[0]).toMatchObject({ id: "write", bot_id: "", role: "writer" });
    expect(handlers.onSaved).toHaveBeenCalledTimes(1);
  });

  it("checks no AI company for a role that has no bot yet", async () => {
    await mount(spec);
    await click(node("write")!);
    await choose(field<HTMLSelectElement>("Bot"), "role:writer");
    expect(panel().textContent).toContain("No bot chosen in Delivery setup yet");
    expect(host.textContent).not.toContain("both use");
    expect(host.querySelector(".warning-text")).toBeNull();
    expect(button("Save").disabled).toBe(false);
  });

  it("advises on two steps that should differ but take the bot of one role, and still saves", async () => {
    await mount(spec);
    await click(node("write")!);
    await choose(field<HTMLSelectElement>("Bot"), "role:writer");
    await click(node("review")!);
    await choose(field<HTMLSelectElement>("Bot"), "role:writer");
    const sameRole =
      "Review and Write both take the bot chosen for “Writes the code” in Delivery setup, so they always use the same AI company. The workflow runs either way.";
    expect(panelAdvice()).toEqual([sameRole]);
    expect(listedAdvice()).toEqual([sameRole]);
    expect(node("review")?.className).toBe("wf-advice");
    expect(host.querySelector(".error-text")).toBeNull();
    expect(button("Save").disabled).toBe(false);
    await click(button("Save"));
    const [write, review] = saved("update_workflow").def.steps;
    expect([write, review]).toMatchObject([{ role: "writer" }, { role: "writer", independent_of: ["write"] }]);
    expect(handlers.onSaved).toHaveBeenCalledTimes(1);
  });

  it("the run map says a review Sonata skipped was skipped", async () => {
    const step = nodeTypes.step as unknown as ComponentType<Props>;
    const data = { name: "Review", handle: "critic", color: "", problem: false, approval: false, visits: 1 };
    await act(async () => root.render(createElement(step, { data: { ...data, skipped: true } })));
    expect(host.querySelector(".wf-skipped")?.textContent).toBe("Skipped");
    await act(async () => root.render(createElement(step, { data })));
    expect(host.querySelector(".wf-skipped")).toBeNull();
  });

  it("the canvas names the role's bot, or says the role has none yet", async () => {
    const step = nodeTypes.step as unknown as ComponentType<Props>;
    const data = { name: "Write", handle: "", color: "", problem: false, approval: false, role: "writer" };
    await act(async () => root.render(createElement(step, { data })));
    expect(host.textContent).toBe("WriteNo bot chosen in Delivery setup yet");
    await act(async () => root.render(createElement(step, { data: { ...data, handle: "plan" } })));
    expect(host.textContent).toBe("Write@plan");
  });

  it("Delete or Backspace removes the selection, but not while typing", async () => {
    await mount(shipIt);
    await click(node("build")!);
    await press("Backspace", field<HTMLInputElement>("Step name"));
    expect(node("build")).not.toBeNull();
    await press("Delete");
    expect(node("build")).toBeNull();
    expect(edge("plan:0")).toBeNull();

    await click(node("start")!);
    await press("Backspace");
    expect(node("start")).not.toBeNull();

    await click(edge("start:0")!);
    await press("Backspace");
    expect(edge("start:0")).toBeNull();
    expect(host.textContent).toContain("Choose which step the workflow starts with.");
  });
});
