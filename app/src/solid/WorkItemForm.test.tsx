import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { BotView, DeliveryRoles, DeliveryView, WorkItem, Workflow, WorkflowStep } from "../api";
import i18n from "./i18n";
import WorkItemForm, { type TaskCreation } from "./WorkItemForm";

const tauri = vi.hoisted(() => ({
  invoked: [] as [string, unknown][],
  workflows: [] as unknown[],
  delivery: null as unknown,
  deliveryFails: false,
  refusal: null as unknown,
  asked: 0,
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args: unknown) => {
    tauri.invoked.push([command, args]);
    if (command === "list_workflows") return Promise.resolve(tauri.workflows);
    if (command === "get_delivery_settings")
      return tauri.deliveryFails ? Promise.reject(new Error("unreadable")) : Promise.resolve(tauri.delivery);
    if (command === "create_work_item" && tauri.refusal !== null) return Promise.reject(tauri.refusal);
    return Promise.resolve(null);
  },
}));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  ask: async () => {
    tauri.asked++;
    return true;
  },
  open: async () => null,
}));

const bot = (id: string): BotView => ({
  id,
  project_id: "default",
  handle: id,
  display_name: id,
  color: "#456789",
  provider: "claude",
  model: null,
  instructions: "",
  config_version: 1,
  skill_ids: [],
  created_at: "t",
  updated_at: "t",
  status: "idle",
});
const bots = [bot("b-writer"), bot("b-reviewer")];
const step = (id: string, extra: Partial<WorkflowStep> = {}): WorkflowStep => ({
  id,
  name: id[0].toUpperCase() + id.slice(1),
  bot_id: "b-writer",
  instructions: "Do it.",
  arrows: [{ to: "done", outcome: null }],
  pos: null,
  ...extra,
});
const workflow = (id: string, name: string, steps: WorkflowStep[], when_to_use = ""): Workflow => ({
  project_id: "default",
  id,
  name,
  when_to_use,
  created_at: "t",
  updated_at: "t",
  def: { version: 1, start: steps[0].id, steps, start_pos: null, done_pos: null },
});
const approved = workflow("approved", "Approved plan", [
  step("plan", { arrows: [{ to: "approve", outcome: null }] }),
  step("approve", {
    kind: "approval",
    bot_id: "",
    arrows: [
      { to: "done", outcome: "approved" },
      { to: "plan", outcome: "changes_requested" },
    ],
  }),
]);
const gone = workflow("gone", "Quick fix", [step("fix", { bot_id: "b-gone" })]);
const feature = workflow(
  "feature",
  "Dev: Feature",
  [
    step("write", { bot_id: "", role: "writer", arrows: [{ to: "check", outcome: null }] }),
    step("check", { bot_id: "", role: "reviewer" }),
  ],
  "A change that needs a spec and a review.",
);
const summary = workflow("summary", "Summary", [step("sum")], "Sums up a long thread.");
const view = (roles: DeliveryRoles | null, allow_no_review?: boolean): DeliveryView => ({
  settings: roles && {
    repository: "/code",
    base_branch: "main",
    separate_copies: true,
    workflows: [],
    test_command: "",
    test_environment: "",
    browser_qa: false,
    roles,
    ...(allow_no_review ? { allow_no_review } : {}),
  },
  problems: [],
  check: { status: "not_checked", checked_at: null, items: [], task_id: null },
  copies: 0,
});
const SETUP = "This workflow uses the bots chosen in Delivery setup. Ask whoever set up the project to finish it.";

let dispose: () => void, host: HTMLElement;
const onSaved = vi.fn();
async function mount(workflows: Workflow[], selected: string, delivery: DeliveryView | null = view(null)) {
  await open(workflows, { id: 1, executor: { kind: "workflow", id: selected } }, delivery);
}
const onClose = vi.fn();
async function open(workflows: Workflow[], creation: TaskCreation, delivery: DeliveryView | null = view(null)) {
  tauri.workflows = workflows;
  tauri.delivery = delivery;
  host = document.createElement("div");
  document.body.append(host);
  await interact(
    async () =>
      (dispose = mountView(host, () => (
        <WorkItemForm creation={creation} bots={bots} siblings={[]} onClose={onClose} onSaved={onSaved} />
      ))),
  );
}
const form = () => host.querySelector<HTMLFormElement>(".work-form")!;
const select = () => form().querySelector("select")!;
const create = () => [...form().querySelectorAll("button")].find((b) => b.textContent === "Create task")!;
async function describeTask(text: string) {
  await interact(async () => {
    const box = form().querySelector("textarea")!;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(box, text);
    box.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function choose(value: string) {
  await interact(async () => {
    select().value = value;
    select().dispatchEvent(new Event("change", { bubbles: true }));
  });
}
const created = () => tauri.invoked.filter(([command]) => command === "create_work_item").map(([, args]) => args);

describe("the task form", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  afterEach(async () => {
    await interact(async () => dispose());
    host.remove();
    tauri.invoked = [];
    tauri.deliveryFails = false;
    tauri.refusal = null;
    onSaved.mockReset();
  });

  it("creates a task with a workflow that has an approval step", async () => {
    await mount([approved], "approved");
    await describeTask("Plan the release");
    expect(form().textContent).not.toContain("has no bot");
    expect(create().disabled).toBe(false);
    await interact(async () => create().click());
    expect(created()).toEqual([
      {
        input: {
          parent_id: null,
          title: "",
          instructions: "Plan the release",
          manual_start: false,
          depends_on: [],
          files: [],
          executor: { kind: "workflow", name: "Approved plan" },
        },
      },
    ]);
  });

  it("still blocks a workflow whose step's own bot is gone", async () => {
    await mount([gone], "gone");
    await describeTask("Fix the typo");
    expect(form().textContent).toContain("Step Fix has no bot.");
    expect(create().disabled).toBe(true);
  });

  it("lists the workflows that change the code first, and says when to use the selected workflow", async () => {
    await mount([summary, feature], "feature");
    const groups = [...select().querySelectorAll("optgroup")].map((g) => [
      g.label,
      ...[...g.querySelectorAll("option")].map((o) => o.textContent),
    ]);
    expect(groups).toEqual([
      ["Change the code", "Dev: Feature"],
      ["Bots", "b-writer", "b-reviewer"],
      ["Workflows", "Summary"],
    ]);
    expect(form().textContent).toContain("A change that needs a spec and a review.");
    await choose("workflow:summary");
    expect(form().textContent).toContain("Sums up a long thread.");
    expect(form().textContent).not.toContain("A change that needs a spec and a review.");
    await choose("bot:b-writer");
    expect(form().textContent).not.toContain("Sums up a long thread.");
  });

  it("lists the Development routes in the pack's order, Fix a defect among them once it is installed", async () => {
    // The engine lists workflows by name.
    const routes = ["Dev: Feature", "Dev: Fix a defect", "Dev: Large feature", "Dev: Quick fix"].map(
      (name, i): Workflow => ({ ...feature, id: `route${i}`, name }),
    );
    await mount([...routes, summary], "route1");
    const group = select().querySelector("optgroup")!;
    expect([group.label, ...[...group.querySelectorAll("option")].map((o) => o.textContent)]).toEqual([
      "Change the code",
      "Dev: Quick fix",
      "Dev: Fix a defect",
      "Dev: Feature",
      "Dev: Large feature",
    ]);
    expect(select().value).toBe("workflow:route1");
  });

  it("shows no code group when no workflow takes its bots from Delivery setup", async () => {
    await mount([summary], "summary");
    expect([...select().querySelectorAll("optgroup")].map((g) => g.label)).toEqual(["Bots", "Workflows"]);
  });

  it("shows no empty Workflows group when every workflow takes its bots from Delivery setup", async () => {
    await mount([feature], "feature");
    expect([...select().querySelectorAll("optgroup")].map((g) => g.label)).toEqual(["Change the code", "Bots"]);
  });

  it("asks for Delivery setup when the project has none", async () => {
    await mount([feature], "feature", view(null));
    await describeTask("Add dark mode");
    expect(form().textContent).toContain(SETUP);
    expect(form().textContent).not.toContain("has no bot");
    expect(create().disabled).toBe(true);
  });

  it.each([
    ["has no bot", { writer: "b-writer", reviewer: null, qa: null }],
    ["has a bot no longer in the project", { writer: "b-writer", reviewer: "b-gone", qa: null }],
  ])("asks for Delivery setup when a role the workflow uses %s", async (_, roles) => {
    await mount([feature], "feature", view(roles));
    await describeTask("Add dark mode");
    expect(form().textContent).toContain(SETUP);
    expect(create().disabled).toBe(true);
  });

  it("creates a task with a workflow whose roles have bots, whatever the roles it doesn't use", async () => {
    await mount([feature], "feature", view({ writer: "b-writer", reviewer: "b-reviewer", qa: null }));
    await describeTask("Add dark mode");
    expect(form().textContent).not.toContain(SETUP);
    expect(create().disabled).toBe(false);
    await interact(async () => create().click());
    expect(created()).toEqual([
      { input: expect.objectContaining({ executor: { kind: "workflow", name: "Dev: Feature" } }) },
    ]);
    expect(onSaved).toHaveBeenCalled();
  });

  it("leaves the check to Sonata when it can't read Delivery setup, and shows why Sonata refused, naming the role", async () => {
    tauri.deliveryFails = true;
    tauri.refusal = { code: "deliveryRoleNotSet", params: { role: "reviewer" } };
    await mount([feature], "feature");
    await describeTask("Add dark mode");
    expect(form().textContent).not.toContain(SETUP);
    await interact(async () => create().click());
    expect(form().textContent).toContain(
      "Delivery setup has no bot for “Reviews the code”. Ask whoever set up the project to choose one.",
    );
    expect(onSaved).not.toHaveBeenCalled();
  });

  it("reads Delivery setup once, when it opens", async () => {
    await mount([summary, feature], "feature", view({ writer: "b-writer", reviewer: "b-reviewer", qa: null }));
    await choose("workflow:summary");
    await choose("workflow:feature");
    expect(tauri.invoked.filter(([command]) => command === "get_delivery_settings")).toHaveLength(1);
  });
});

describe("a workflow that proves a defect", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  afterEach(async () => {
    await interact(async () => dispose());
    host.remove();
    tauri.invoked = [];
    onSaved.mockReset();
  });
  const defect = workflow("defect", "Dev: Fix a defect", [
    step("reproduce", { bot_id: "", role: "writer", verdict: { evidence: "receipt", proves: "fails_first" } }),
  ]);
  const roles = { writer: "b-writer", reviewer: "b-reviewer", qa: null };
  const copies = (on: boolean): DeliveryView => {
    const set = view(roles);
    return { ...set, settings: { ...set.settings!, separate_copies: on } };
  };
  const NEEDS_COPIES =
    "Dev: Fix a defect proves the defect with commits in Sonata's copy of the code. " +
    "Turn on “Work in a separate copy of the code” in Delivery setup to run it.";

  it("says why it can't run where Delivery setup gives tasks no copy of the code, and creates nothing", async () => {
    await mount([defect, feature], "defect", copies(false));
    await describeTask("Prices lose their last zero");
    expect(form().textContent).toContain(NEEDS_COPIES);
    expect(create().disabled).toBe(true);
    await choose("workflow:feature");
    expect(form().textContent).not.toContain(NEEDS_COPIES);
    expect(create().disabled).toBe(false);
  });

  it("is created where each task gets its own copy of the code", async () => {
    await mount([defect], "defect", copies(true));
    await describeTask("Prices lose their last zero");
    expect(form().textContent).not.toContain(NEEDS_COPIES);
    await interact(async () => create().click());
    expect(created()).toEqual([
      { input: expect.objectContaining({ executor: { kind: "workflow", name: "Dev: Fix a defect" } }) },
    ]);
  });

  it("leaves a subtask to Sonata, which knows whether its delivery already has a copy", async () => {
    const parent = { id: "parent", title: "Prices", parent_id: null } as unknown as WorkItem;
    await open([defect], { id: 1, parent, executor: { kind: "workflow", id: "defect" } }, copies(false));
    await describeTask("Prices lose their last zero");
    expect(form().textContent).not.toContain(NEEDS_COPIES);
    expect(create().disabled).toBe(false);
  });

  it("shows Sonata's refusal when Delivery setup changed after the form read it", async () => {
    tauri.refusal = { code: "deliveryProofNeedsCopies", params: { workflow: "Dev: Fix a defect" } };
    await mount([defect], "defect", copies(true));
    await describeTask("Prices lose their last zero");
    await interact(async () => create().click());
    expect(form().textContent).toContain(NEEDS_COPIES);
    expect(onSaved).not.toHaveBeenCalled();
    tauri.refusal = null;
  });
});

describe("a task a bot drafted", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  afterEach(async () => {
    await interact(async () => dispose());
    host.remove();
    tauri.invoked = [];
    tauri.asked = 0;
    onSaved.mockReset();
    onClose.mockReset();
  });
  const roles = view({ writer: "b-writer", reviewer: "b-reviewer", qa: null });
  const drafted = (executor?: TaskCreation["executor"]): TaskCreation => ({
    id: 1,
    executor,
    title: "Export notes as CSV",
    instructions: "Let people export their notes as CSV.",
    files: ["/data/result-evidence/01/mockup.png"],
    drafted: { bot: "master", workflow: "Dev: Feature" },
  });
  const title = () => form().querySelector<HTMLInputElement>("input.editor-title")!;
  async function retitle(text: string) {
    await interact(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(title(), text);
      title().dispatchEvent(new Event("input", { bubbles: true }));
    });
  }

  it("opens filled in, says who drafted it above the request and what was suggested by the select", async () => {
    await open([summary, feature], drafted({ kind: "workflow", id: "feature" }), roles);
    expect(title().value).toBe("Export notes as CSV");
    expect(form().querySelector("textarea")!.value).toBe("Let people export their notes as CSV.");
    expect(form().querySelector(".task-files")?.textContent).toContain("mockup.png");
    expect(select().value).toBe("workflow:feature");
    const note = form().querySelector(".work-drafted")!;
    expect(note.textContent).toBe("Drafted by @master. Check it before you create the task.");
    expect(
      note.compareDocumentPosition(form().querySelector("textarea")!) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(form().querySelector(".property-controls")?.textContent).toContain("Suggested: Dev: Feature");
    expect(created()).toEqual([]);
  });

  it("keeps every field editable and creates only what the user leaves when they press Create", async () => {
    await open([summary, feature], drafted({ kind: "workflow", id: "feature" }), roles);
    await retitle("Export notes");
    await describeTask("Export the notes as CSV, with a header row.");
    await choose("workflow:summary");
    await interact(async () => form().querySelector<HTMLButtonElement>(".task-files button")!.click());
    expect(created()).toEqual([]);
    await interact(async () => create().click());
    expect(created()).toEqual([
      {
        input: {
          parent_id: null,
          title: "Export notes",
          instructions: "Export the notes as CSV, with a header row.",
          manual_start: false,
          depends_on: [],
          files: [],
          executor: { kind: "workflow", name: "Summary" },
        },
      },
    ]);
  });

  it("creates the task as drafted, held for a manual start when the user chooses so", async () => {
    await open([summary, feature], drafted({ kind: "workflow", id: "feature" }), roles);
    await interact(async () =>
      [...form().querySelectorAll("button")].find((b) => b.textContent === "Start automatically")!.click(),
    );
    await interact(async () => form().querySelector<HTMLInputElement>('input[type="radio"]:not(:checked)')!.click());
    await interact(async () => create().click());
    expect(created()).toEqual([
      {
        input: {
          parent_id: null,
          title: "Export notes as CSV",
          instructions: "Let people export their notes as CSV.",
          manual_start: true,
          depends_on: [],
          files: ["/data/result-evidence/01/mockup.png"],
          executor: { kind: "workflow", name: "Dev: Feature" },
        },
      },
    ]);
  });

  it("selects nothing when the suggested workflow is no longer in the project", async () => {
    await open([summary], drafted(), roles);
    expect(select().value).toBe("");
    expect(select().selectedOptions[0]?.textContent).toBe("Select a bot or workflow");
    expect(form().querySelector(".property-controls")?.textContent).toContain("Suggested: Dev: Feature");
    expect(create().disabled).toBe(true);
    await choose("workflow:summary");
    expect(create().disabled).toBe(false);
  });

  it("closes without asking while it is as drafted, since the card in the chat keeps the suggestion", async () => {
    const close = () =>
      interact(async () => form().querySelector<HTMLButtonElement>('button[aria-label="Close"]')!.click());
    await open([summary, feature], drafted({ kind: "workflow", id: "feature" }), roles);
    await close();
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(tauri.asked).toBe(0);
    await describeTask("Export the notes as CSV, with a header row.");
    await close();
    expect(tauri.asked).toBe(1);
  });
});

describe("the review a task asks for", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  afterEach(async () => {
    await interact(async () => dispose());
    host.remove();
    tauri.invoked = [];
    onSaved.mockReset();
  });
  const quick = workflow("quick", "Dev: Quick fix", [
    step("change", { bot_id: "", role: "writer", arrows: [{ to: "review", outcome: null }] }),
    step("review", {
      bot_id: "",
      role: "reviewer",
      review: { maker: "change", max_rounds: 3, scaled: true },
      arrows: [
        { to: "done", outcome: "passed" },
        { to: "change", outcome: "changes_needed" },
      ],
    }),
  ]);
  const roles = { writer: "b-writer", reviewer: "b-reviewer", qa: null };
  const property = (label: string) =>
    [...form().querySelectorAll<HTMLButtonElement>(".property-controls button")].find((b) => b.textContent === label);
  async function pick(label: string) {
    await interact(async () => property("One reviewer")!.click());
    const radio = [...form().querySelectorAll("label")].find((l) => l.textContent === label)!.querySelector("input")!;
    await interact(async () => radio.click());
  }

  it("is offered only for a workflow a task may skip the review of, where Delivery setup allows it", async () => {
    await mount([quick, feature], "quick", view(roles));
    expect(property("One reviewer")).toBeUndefined();
    await interact(async () => dispose());
    host.remove();
    await mount([quick, feature], "quick", view(roles, true));
    expect(property("One reviewer")).toBeDefined();
    await choose("workflow:feature");
    expect(property("One reviewer")).toBeUndefined();
  });

  it("is one reviewer unless the user picks No review, which the task asks for", async () => {
    await mount([quick, feature], "quick", view(roles, true));
    await describeTask("Fix the export label");
    await pick("No review");
    expect(property("No review")).toBeDefined();
    expect(form().querySelector("fieldset legend")?.textContent).toBe("Review");
    await interact(async () => create().click());
    expect(created()).toEqual([
      {
        input: expect.objectContaining({
          review_depth: "none",
          executor: { kind: "workflow", name: "Dev: Quick fix" },
        }),
      },
    ]);
  });

  it("asks for one reviewer when the user picks No review and then a workflow that can't skip it", async () => {
    await mount([quick, feature], "quick", view(roles, true));
    await describeTask("Fix the export label");
    await pick("No review");
    await choose("workflow:feature");
    await interact(async () => create().click());
    expect(created()).toEqual([{ input: expect.not.objectContaining({ review_depth: expect.anything() }) }]);
  });

  it("shows the review a bot suggested, quoted as the bot's, and leaves the choice to the user", async () => {
    const creation: TaskCreation = {
      id: 1,
      executor: { kind: "workflow", id: "quick" },
      title: "Fix the label",
      instructions: "The export button says Exprot.",
      drafted: { bot: "master", workflow: "Dev: Quick fix", review: "none" },
    };
    await open([quick], creation, view(roles, true));
    expect(form().querySelector(".property-controls")?.textContent).toContain("@master suggests: No review");
    expect(property("One reviewer")).toBeDefined();
    await interact(async () => create().click());
    expect(created()).toEqual([{ input: expect.not.objectContaining({ review_depth: expect.anything() }) }]);
  });
});
