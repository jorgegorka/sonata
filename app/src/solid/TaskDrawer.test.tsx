import { createSignal } from "solid-js";
import { onSettled } from "solid-js";
import { api } from "../api";
import { subscribe } from "./resources";
import { useProject } from "./context";
import { markup, interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { beforeAll, describe, expect, it, vi } from "vitest";
import type {
  BotView,
  RunGlance,
  RunView,
  SessionActivity,
  SessionView,
  ThreadSummary,
  UiEvent,
  WorkflowStep,
} from "../api";
import { buildDoneTasks, buildTasks, type BoardTask } from "../board";
import { type DrawerView } from "../drawer";
import i18n from "./i18n";
import { DrawerFrame, HandoffList } from "./TaskDrawer";

const tauri = vi.hoisted(() => ({
  invoked: [] as [string, unknown][],
  run: null as unknown,
  listeners: [] as ((event: { payload: unknown }) => void)[],
  asked: [] as string[],
  answer: true,
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  ask: (message: string) => {
    tauri.asked.push(message);
    return Promise.resolve(tauri.answer);
  },
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args: unknown) => {
    tauri.invoked.push([command, args]);
    return Promise.resolve(command === "get_workflow_run" ? tauri.run : null);
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (_name: string, handler: (event: { payload: unknown }) => void) => {
    tauri.listeners.push(handler);
    return Promise.resolve(() => {});
  },
}));
vi.mock("./WorkflowMap", () => ({
  default: ({
    def,
    state,
    onOpenStep,
  }: {
    def: { steps: { id: string; name: string }[] };
    state?: { steps: Record<string, { visits: number }> };
    onOpenStep?: (id: string) => void;
  }) => (
    <div class="map">
      {def.steps.map((step) => (
        <button data-step={step.id} onClick={() => onOpenStep?.(step.id)}>
          {`${step.name} ×${state?.steps[step.id]?.visits ?? 0}`}
        </button>
      ))}
    </div>
  ),
}));

const bot = (id: string, handle: string, display_name: string): BotView => ({
  project_id: "default",
  id,
  handle,
  display_name,
  color: "#4f46e5",
  provider: "claude",
  model: null,
  instructions: "",
  config_version: 1,
  skill_ids: [],
  created_at: "t",
  updated_at: "t",
  status: "idle",
});
const bots = [bot("b1", "master", "Master"), bot("b2", "feature", "Feature"), bot("b3", "testing", "Testing")];

const s = (id: string, bot_id: string, extra: Partial<SessionView> = {}): SessionView => ({
  project_id: "default",
  id,
  bot_id,
  number: 1,
  title: null,
  provider_session_id: null,
  session_config_version: null,
  opened_by: null,
  created_at: "2026-11-04T09:00:00.000Z",
  last_activity_at: "2026-11-04T10:00:00.000Z",
  archived_at: null,
  waiting_question_id: null,
  waiting_options: [],
  waiting_since: null,
  open_request_id: null,
  seen_at: null,
  status: "idle",
  ...extra,
});

const NOW = new Date("2026-11-04T12:00:00.000Z");
const nothing = () => {};

const sessions = [
  s("m", "b1", { title: "Fix the login" }),
  s("f", "b2", { opened_by: "m", created_at: "2026-11-04T09:01:00.000Z" }),
  s("t", "b3", { opened_by: "f", created_at: "2026-11-04T09:02:00.000Z", status: "working" }),
];
const [task] = buildTasks({
  sessions,
  activity: {},
  glances: {},
  attentionSince: {},
  paused: false,
  limits: [],
  providers: {},
});

function drawer(view: DrawerView, withTask = true, activity: Record<string, SessionActivity> = {}): string {
  return markup(() => (
    <TaskDrawer
      task={withTask ? task : null}
      drawer={view}
      bots={bots}
      sessions={sessions}
      activity={activity}
      now={NOW}
      onShow={nothing}
      onOpenFull={nothing}
      onMarkDone={nothing}
      onClose={nothing}
      onError={nothing}
    >
      <p>the chat</p>
    </TaskDrawer>
  ));
}

describe("the task drawer", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  it("the drawer's header has the trail, Hand-offs, Open the full chat, Mark done and Close", () => {
    const html = drawer({ root: "m", show: { kind: "session", id: "f" } });
    expect(html).toContain("Fix the login");
    for (const handle of ["@master", "@feature", "@testing"]) expect(html).toContain(handle);
    for (const label of ["Hand-offs", "Open the full chat", "Mark done", "Close"]) expect(html).toContain(label);
    expect(html).toContain("Working");
    expect(html).not.toContain("<select");
    expect(html).toContain("<p>the chat</p>");
  });

  it("marks the chat shown in the trail", () => {
    const html = drawer({ root: "m", show: { kind: "session", id: "f" } });
    const current = /<button[^>]*aria-current="true"[^>]*>([\s\S]*?)<\/button>/.exec(html);
    expect(current?.[1]).toContain("@feature");
    expect(html.split('aria-current="true"').length - 1).toBe(1);
  });

  it("marks each member of the trail with a message the user has not read", () => {
    const unread = (id: string): SessionActivity => ({
      session_id: id,
      working_on: null,
      queued: 0,
      question: null,
      last_sent: null,
      cut_off: null,
      last_reply: null,
      last_for_user_at: "2026-11-04T11:00:00.000Z",
      run_of: null,
      workflow: null,
    });
    const html = drawer({ root: "m", show: { kind: "session", id: "m" } }, true, { f: unread("f") });
    const entries = html.split('<li class="trail-entry">').slice(1);
    const marked = entries.map((entry) => entry.includes('role="img" aria-label="Unread"'));
    expect(marked).toEqual([false, true, false]);
    expect(drawer({ root: "m", show: { kind: "session", id: "m" } })).not.toContain('aria-label="Unread"');
  });

  it("marks each member of the trail that needs the user", () => {
    const needing = [
      s("m", "b1", { title: "Fix the login", status: "needs_attention" }),
      s("f", "b2", { opened_by: "m", created_at: "2026-11-04T09:01:00.000Z" }),
      s("t", "b3", { opened_by: "f", created_at: "2026-11-04T09:02:00.000Z", waiting_since: NOW.toISOString() }),
    ];
    const [both] = buildTasks({
      sessions: needing,
      activity: {},
      glances: {},
      attentionSince: {},
      paused: false,
      limits: [],
      providers: {},
    });
    const html = markup(() => (
      <TaskDrawer
        task={both}
        drawer={{ root: "m", show: { kind: "session", id: "m" } }}
        bots={bots}
        sessions={needing}
        activity={{}}
        now={NOW}
        onShow={nothing}
        onOpenFull={nothing}
        onMarkDone={nothing}
        onClose={nothing}
        onError={nothing}
      >
        <p>the chat</p>
      </TaskDrawer>
    ));
    const entries = html.split('<li class="trail-entry">').slice(1);
    expect(entries.map((entry) => /<span(?=[^>]*role="img")(?=[^>]*aria-label="Needs you")/.test(entry))).toEqual([
      true,
      false,
      true,
    ]);
    expect(entries[0]).toContain('class="state-dot blocked"');
    expect(entries[2]).toContain('class="state-dot waits"');
    expect(drawer({ root: "m", show: { kind: "session", id: "m" } })).not.toContain('aria-label="Needs you"');
  });

  it("presses Hand-offs while they show, and offers no full chat for them", () => {
    const html = drawer({ root: "m", show: { kind: "handoffs" } });
    expect(html).toMatch(/<button[^>]*aria-pressed="true"[^>]*>Hand-offs<\/button>/);
    expect(html).not.toContain('aria-current="true"');
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*aria-label="Open the full chat"/);
  });
});

describe("the hand-offs list", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  const thread: ThreadSummary = {
    id: "th",
    participant_a: "b2",
    participant_b: "b3",
    session_a: "f",
    session_b: "t",
    last_message_at: "2026-11-04T10:00:00.000Z",
  };

  it("names each thread by its two ends", () => {
    const html = markup(() => <HandoffList threads={[thread]} bots={bots} sessions={sessions} onOpen={nothing} />);
    expect(html).toContain("@feature");
    expect(html).toContain("@testing");
    expect(html).toContain("↔");
  });

  it("says so when no bot handed the task on", () => {
    const html = markup(() => <HandoffList threads={[]} bots={bots} sessions={sessions} onOpen={nothing} />);
    expect(html).toContain("No hand-offs yet");
  });
});

describe("a workflow run in the drawer", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  const glance = (extra: Partial<RunGlance> = {}): RunGlance => ({
    run_id: "r1",
    name: "Ticket to merge request",
    status: "running",
    step: "Review",
    handle: "testing",
    visit: 1,
    pause: null,
    outcomes: [],
    holder: null,
    gated: false,
    round: null,
    independence: null,
    approval: null,
    decision: null,
    role: null,
    send_back: null,
    ...extra,
  });
  const step = (id: string, name: string, bot_id: string, to: string): WorkflowStep => ({
    id,
    name,
    bot_id,
    instructions: "x",
    arrows: [{ to, outcome: null }],
    pos: null,
  });
  const runActivity = (id: string, workflow: RunGlance): SessionActivity => ({
    session_id: id,
    working_on: null,
    queued: 0,
    question: null,
    last_sent: null,
    cut_off: null,
    last_reply: null,
    last_for_user_at: null,
    run_of: null,
    workflow,
  });
  const visit = (id: string, ord: number, step_id: string, session_id: string | null) => ({
    id,
    run_id: "r1",
    ord,
    step_id,
    n: 1,
    session_id,
    request_message: "x",
    result_message: null,
    outcome: null,
    verdict: null,
    reminded: false,
    started_at: "t",
    ended_at: "t",
  });
  const run: RunView = {
    run: {
      project_id: "default",
      id: "r1",
      workflow_id: "w1",
      name: "Ticket to merge request",
      def: {
        version: 1,
        start: "s1",
        steps: [step("s1", "Implement", "b2", "s2"), step("s2", "Review", "b3", "s1")],
        start_pos: null,
        done_pos: null,
      },
      request: "TASK-1",
      request_files: [],
      opener_session: null,
      request_by: null,
      root_session: "m",
      status: "running",
      pause: null,
      extra_visits: {},
      created_at: "t",
      ended_at: null,
    },
    visits: [visit("v1", 1, "s1", "m"), visit("v2", 2, "s2", "t"), visit("v3", 3, "s1", "f")],
    overrides: [],
  };
  const changed = (run_id: string): UiEvent => ({
    type: "workflow_run_changed",
    project_id: "default",
    run_id,
    name: "Ticket to merge request",
    status: "running",
    pause: null,
    step: "Review",
    session_ids: ["t"],
  });

  const toggle = (host: HTMLElement) => host.querySelector<HTMLButtonElement>(".drawer-run button[aria-expanded]")!;

  it("keeps visibility within a task, preserves the chat, and resets for a reopened task or another task or run", async () => {
    tauri.run = run;
    const withRun = { ...task, workflow: glance() };
    const host = document.createElement("div");
    let dispose!: () => void;
    const [active, setActive] = createSignal<BoardTask | null>(null);
    const [view, setView] = createSignal<DrawerView>({ root: "m", show: { kind: "session", id: "m" } });
    dispose = mountView(host, () => (
      <TaskDrawer
        task={active()}
        drawer={view()}
        bots={bots}
        sessions={sessions}
        activity={{}}
        now={NOW}
        onShow={nothing}
        onOpenFull={nothing}
        onMarkDone={nothing}
        onClose={nothing}
        onError={nothing}
      >
        <p>the chat</p>
        <textarea aria-label="Message" value="Unsent draft" />
      </TaskDrawer>
    ));
    const render = async (
      current: BoardTask | null = withRun,
      show: DrawerView["show"] = { kind: "session", id: "m" },
    ) => {
      await interact(() => {
        setActive(current);
        setView({ root: current?.id ?? "m", show });
      });
    };
    const expectCollapsed = () => {
      expect(toggle(host).textContent).toBe("Show workflow");
      expect(toggle(host).getAttribute("aria-expanded")).toBe("false");
      expect(host.querySelector(".drawer-run-map")).toBeNull();
    };

    await render();
    expectCollapsed();
    const draft = host.querySelector("textarea")!;
    const chat = host.querySelector(".drawer-body")!;
    draft.value = "Edited draft";
    chat.scrollTop = 42;
    await interact(async () => toggle(host).click());
    expect(toggle(host).textContent).toBe("Hide workflow");
    const mapId = toggle(host).getAttribute("aria-controls");
    expect(host.querySelector(".drawer-run-map")?.parentElement?.id).toBe(mapId);

    for (const show of [
      { kind: "session", id: "t" },
      { kind: "handoffs" },
      { kind: "thread", id: "thread1" },
    ] as const) {
      await render(withRun, show);
      expect(toggle(host).getAttribute("aria-expanded")).toBe("true");
    }
    await interact(async () => toggle(host).click());
    expectCollapsed();
    expect(host.querySelector("textarea")).toBe(draft);
    expect(draft.value).toBe("Edited draft");
    expect(host.querySelector(".drawer-body")).toBe(chat);
    expect(chat.scrollTop).toBe(42);

    await interact(async () => toggle(host).click());
    await render({ ...withRun, id: "another-task" });
    expectCollapsed();
    await interact(async () => toggle(host).click());
    await render({ ...withRun, id: "another-task", workflow: glance({ run_id: "r2" }) });
    expectCollapsed();
    await interact(async () => toggle(host).click());
    await render(null);
    await render({ ...withRun, id: "another-task", workflow: glance({ run_id: "r2" }) });
    expectCollapsed();
    await render(task);
    expect(toggle(host)).toBeNull();
    await interact(async () => dispose());
  });

  it("shows archived workflow history without execution controls or links to live sessions", async () => {
    tauri.run = run;
    const archived = sessions.map((s) => ({ ...s, archived_at: NOW.toISOString() }));
    archived[1].archived_at = "2026-11-01T00:00:00.000Z";
    const [done] = buildDoneTasks({
      sessions: archived,
      activity: { t: runActivity("t", glance({ status: "paused" })) },
    });
    const onShow = vi.fn();
    const host = document.createElement("div");
    let dispose!: () => void;
    await interact(
      async () =>
        (dispose = mountView(host, () => (
          <TaskDrawer
            task={done}
            drawer={{ root: done.id, show: { kind: "session", id: done.id }, archivedAt: done.root.archived_at! }}
            bots={bots}
            sessions={archived}
            activity={{}}
            now={NOW}
            onShow={onShow}
            onOpenFull={nothing}
            onMarkDone={nothing}
            onClose={nothing}
            onError={nothing}
          >
            <p>archived chat</p>
          </TaskDrawer>
        ))),
    );
    expect(host.querySelectorAll(".map button")).toHaveLength(0);
    await interact(async () => toggle(host).click());
    expect(host.querySelectorAll(".map button")).toHaveLength(2);
    expect(host.querySelector(".workflow-pause")).toBeNull();
    expect(host.textContent).toContain("Restore");
    expect(host.textContent).not.toContain("Mark done");
    expect(host.textContent).not.toContain("Stop the run");
    await interact(async () => host.querySelector<HTMLButtonElement>('[data-step="s1"]')!.click());
    expect(onShow).not.toHaveBeenCalled();
    await interact(async () => host.querySelector<HTMLButtonElement>('[data-step="s2"]')!.click());
    expect(onShow).toHaveBeenCalledWith({ kind: "session", id: "t" });
    await interact(async () => dispose());
  });

  it("maps the run on demand, keeps it updated while hidden, and opens a step's latest session", async () => {
    tauri.invoked = [];
    tauri.listeners = [];
    tauri.run = run;
    const [withRun] = buildTasks({
      sessions,
      activity: { t: runActivity("t", glance()) },
      glances: {},
      attentionSince: {},
      paused: false,
      limits: [],
      providers: {},
    });
    const shown: unknown[] = [];
    const host = document.createElement("div");
    document.body.appendChild(host);
    let dispose!: () => void;
    await interact(
      async () =>
        (dispose = mountView(host, () => (
          <TaskDrawer
            task={withRun}
            drawer={{ root: "m", show: { kind: "session", id: "m" } }}
            bots={bots}
            sessions={sessions}
            activity={{}}
            now={NOW}
            onShow={(show) => shown.push(show)}
            onOpenFull={nothing}
            onMarkDone={nothing}
            onClose={nothing}
            onError={nothing}
          >
            <p>the chat</p>
          </TaskDrawer>
        ))),
    );
    const reads = () => tauri.invoked.filter(([command]) => command === "get_workflow_run");
    expect(reads()).toEqual([["get_workflow_run", { runId: "r1" }]]);
    expect(host.querySelector(".map")).toBeNull();
    await interact(async () => toggle(host).click());
    const boxes = [...host.querySelectorAll(".map button")].map((b) => b.textContent);
    expect(boxes).toEqual(["Implement ×2", "Review ×1"]);
    await interact(async () => toggle(host).click());
    await interact(async () => tauri.listeners.forEach((listener) => listener({ payload: changed("r2") })));
    expect(reads()).toHaveLength(1);
    tauri.run = { ...run, visits: [...run.visits, visit("v4", 4, "s1", "t")] };
    await interact(async () => tauri.listeners.forEach((listener) => listener({ payload: changed("r1") })));
    expect(reads()).toHaveLength(2);
    expect(host.querySelector(".map")).toBeNull();
    await interact(async () => toggle(host).click());
    expect(host.querySelector('[data-step="s1"]')?.textContent).toBe("Implement ×3");
    await interact(async () => host.querySelector<HTMLElement>('[data-step="s1"]')!.click());
    expect(shown).toEqual([{ kind: "session", id: "t" }]);
    expect(host.querySelector(".workflow-pause")).toBeNull();
    await interact(async () => dispose());
    host.remove();
  });

  it("a running run offers Stop the run, which stops it only once the user confirms", async () => {
    tauri.invoked = [];
    tauri.listeners = [];
    tauri.asked = [];
    tauri.run = run;
    const quiet = sessions.map((x): SessionView => ({ ...x, status: "idle" }));
    const [waiting] = buildTasks({
      sessions: quiet,
      activity: { t: runActivity("t", glance()) },
      glances: {},
      attentionSince: {},
      paused: false,
      limits: [],
      providers: {},
    });
    expect([waiting.column, waiting.kind]).toEqual(["running", "run_waits"]);
    const host = document.createElement("div");
    document.body.appendChild(host);
    let dispose!: () => void;
    await interact(
      async () =>
        (dispose = mountView(host, () => (
          <TaskDrawer
            task={waiting}
            drawer={{ root: "m", show: { kind: "session", id: "m" } }}
            bots={bots}
            sessions={quiet}
            activity={{}}
            now={NOW}
            onShow={nothing}
            onOpenFull={nothing}
            onMarkDone={nothing}
            onClose={nothing}
            onError={nothing}
          >
            <p>the chat</p>
          </TaskDrawer>
        ))),
    );
    expect(host.textContent).toContain("Waiting for @testing's result");
    expect(host.querySelector(".drawer-run-map")).toBeNull();
    const stop = [...host.querySelectorAll<HTMLButtonElement>(".drawer-run button")].find(
      (b) => b.textContent === "Stop the run",
    );
    expect(stop).toBeDefined();
    const stops = () => tauri.invoked.filter(([command]) => command === "stop_run");

    tauri.answer = false;
    await interact(async () => stop!.click());
    expect(tauri.asked).toEqual(["Stop Ticket to merge request? A stopped run cannot be resumed."]);
    expect(stops()).toEqual([]);

    tauri.answer = true;
    await interact(async () => stop!.click());
    expect(tauri.asked).toHaveLength(2);
    expect(stops()).toEqual([["stop_run", { runId: "r1" }]]);
    await interact(async () => dispose());
    host.remove();
  });

  it("lets a paused run choose an outcome while the graph is hidden", async () => {
    tauri.run = run;
    tauri.invoked = [];
    const paused = glance({
      status: "paused",
      pause: { kind: "no_result", step_id: "s2" },
      outcomes: ["Approved", "Revise"],
    });
    const host = document.createElement("div");
    let dispose!: () => void;
    await interact(
      async () =>
        (dispose = mountView(host, () => (
          <TaskDrawer
            task={{ ...task, workflow: paused }}
            drawer={{ root: task.id, show: { kind: "session", id: "m" } }}
            bots={bots}
            sessions={sessions}
            activity={{}}
            now={NOW}
            onShow={nothing}
            onOpenFull={nothing}
            onMarkDone={nothing}
            onClose={nothing}
            onError={nothing}
          >
            <p>the chat</p>
          </TaskDrawer>
        ))),
    );
    expect(host.querySelector(".drawer-run-map")).toBeNull();
    expect(host.textContent).toContain("Review ended without choosing an outcome");
    expect(host.textContent).toContain("Stop the run");
    const approved = [...host.querySelectorAll("button")].find((button) => button.textContent === "Approved")!;
    await interact(async () => approved.click());
    expect(tauri.invoked).toContainEqual(["pick_outcome", { runId: "r1", outcome: "Approved" }]);
    await interact(async () => dispose());
  });

  it("a run waiting for approval says so once and is approved from the drawer", async () => {
    tauri.run = run;
    tauri.invoked = [];
    const waiting = glance({
      status: "paused",
      pause: { kind: "approval", step_id: "s3" },
      step: "Approve",
      handle: null,
      holder: "f",
      approval: {
        approval_id: "a1",
        step: "Approve",
        instructions: "",
        request_message_id: "m1",
        artifacts: [{ name: "fix.diff", sha256: "1a" }],
        changed: [],
        removed: [],
        source_step: "Implement",
        result_message_id: null,
      },
    });
    const [held] = buildTasks({
      sessions,
      activity: { f: runActivity("f", waiting) },
      glances: {},
      attentionSince: {},
      paused: false,
      limits: [],
      providers: {},
    });
    const host = document.createElement("div");
    let dispose!: () => void;
    await interact(
      async () =>
        (dispose = mountView(host, () => (
          <TaskDrawer
            task={held}
            drawer={{ root: held.id, show: { kind: "session", id: "m" } }}
            bots={bots}
            sessions={sessions}
            activity={{}}
            now={NOW}
            onShow={nothing}
            onOpenFull={nothing}
            onMarkDone={nothing}
            onClose={nothing}
            onError={nothing}
          >
            <p>the chat</p>
          </TaskDrawer>
        ))),
    );
    expect(host.textContent!.split("Needs your approval: Approve")).toHaveLength(2);
    const approve = [...host.querySelectorAll("button")].find((button) => button.textContent === "Approve")!;
    await interact(async () => approve.click());
    expect(tauri.invoked).toContainEqual([
      "answer_approval",
      { runId: "r1", approvalId: "a1", answer: "approved", comment: null },
    ]);
    await interact(async () => dispose());
  });

  it("a paused run shows why at the top of the drawer", () => {
    const paused = glance({ status: "paused", pause: { kind: "bot_missing", step_id: "s2" }, handle: null });
    const [held] = buildTasks({
      sessions,
      activity: { t: runActivity("t", paused) },
      glances: {},
      attentionSince: {},
      paused: false,
      limits: [],
      providers: {},
    });
    const html = markup(() => (
      <TaskDrawer
        task={held}
        drawer={{ root: "m", show: { kind: "session", id: "m" } }}
        bots={bots}
        sessions={sessions}
        activity={{}}
        now={NOW}
        onShow={nothing}
        onOpenFull={nothing}
        onMarkDone={nothing}
        onClose={nothing}
        onError={nothing}
      >
        <p>the chat</p>
      </TaskDrawer>
    ));
    expect(html).toContain("Step Review has no bot");
    expect(html).toContain(">Stop the run</button>");
    expect(html.indexOf("Step Review has no bot")).toBeLessThan(html.indexOf("<p>the chat</p>"));
  });
});

function TaskDrawer(props: Parameters<typeof DrawerFrame>[0]) {
  const project = useProject();
  onSettled(() => subscribe(api.onUiEvent, project.receive, props.onError));
  return <DrawerFrame {...props} />;
}
