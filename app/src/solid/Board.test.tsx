import { onSettled } from "solid-js";
import { markup, mountView, interact } from "./testing";
import { vi, beforeAll, describe, expect, it } from "vitest";
import type { BotView, SessionActivity, SessionView } from "../api";
import i18n from "./i18n";
import { WorkBoard as Board, type BoardData } from "./Board";
import { useProject } from "./context";
import { buildTasks } from "../board";
import type { WorkItem } from "../api";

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
const bots = [bot("b1", "master", "Master"), bot("b2", "feature", "Feature")];

const NOW = new Date("2026-11-20T12:00:00.000Z");

const s = (id: string, bot_id: string, extra: Partial<SessionView> = {}): SessionView => ({
  project_id: "default",
  id,
  bot_id,
  number: 1,
  title: null,
  provider_session_id: null,
  session_config_version: null,
  opened_by: null,
  created_at: "2026-11-20T09:00:00.000Z",
  last_activity_at: "2026-11-20T11:00:00.000Z",
  archived_at: null,
  waiting_question_id: null,
  waiting_options: [],
  waiting_since: null,
  open_request_id: null,
  seen_at: null,
  status: "idle",
  ...extra,
});

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => [] }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
const nothing = () => {};
const empty: BoardData = { activity: {}, glances: {}, attentionSince: {} };

function itemsOf(sessions: SessionView[]): WorkItem[] {
  return buildTasks({
    sessions,
    activity: {},
    glances: {},
    attentionSince: {},
    paused: false,
    limits: [],
    providers: {},
  }).map((task) => ({
    id: task.id,
    project_id: "default",
    parent_id: null,
    title: `Session ${task.root.number}`,
    instructions: "",
    state: task.column === "finished" ? "finished" : "working",
    outcome: null,
    primary_session_id: task.root.id,
    session_ids: task.members.map((s) => s.id),
    workflow_run_id: null,
    orchestration_id: null,
    execution: null,
    manual_start: false,
    created_at: task.root.created_at,
    finished_at: task.root.last_activity_at,
    archived_at: null,
    result_message_id: null,
    depends_on: [],
    review_depth: "one",
  }));
}
function board(sessions: SessionView[], data: BoardData = empty, paused = false): string {
  return markup(() => {
    const project = useProject();
    onSettled(() => {
      project.bots.replace(bots);
      project.sessions.replace(sessions);
      project.items.replace(itemsOf(sessions));
    });
    return (
      <Board
        paused={paused}
        limits={[]}
        onOpen={nothing}
        onBrowser={nothing}
        onEdit={nothing}
        onBack={nothing}
        creation={null}
        onCreate={nothing}
        onCloseCreation={nothing}
        onError={nothing}
        data={data}
        now={NOW}
      />
    );
  });
}

function column(html: string, name: string): string {
  const match = new RegExp(`<section[^>]*data-column="${name}"[^>]*>([\\s\\S]*?)</section>`).exec(html);
  expect(match, `column ${name}`).not.toBeNull();
  return match![1];
}

const count = (html: string, part: string) => html.split(part).length - 1;
const countOf = (columnHtml: string) => /<span class="board-count">(\d+)<\/span>/.exec(columnHtml)?.[1];

describe("the task board", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  it("the board lists each task once in its column, with counts", () => {
    const html = board([s("m", "b1"), s("f", "b2", { opened_by: "m", status: "working" })]);
    expect(count(html, "<article")).toBe(1);
    const running = column(html, "running");
    expect(count(running, "<article")).toBe(1);
    expect(running).toContain(">Session 1</button>");
    expect(countOf(running)).toBe("1");
    expect(countOf(column(html, "needs_you"))).toBe("0");
    expect(countOf(column(html, "finished"))).toBe("0");
    expect(column(html, "finished")).toContain("Nothing here");
    expect(html.indexOf('data-column="running"')).toBeLessThan(html.indexOf('data-column="needs_you"'));
    expect(html.indexOf('data-column="needs_you"')).toBeLessThan(html.indexOf('data-column="finished"'));
  });

  it("an empty board offers a new task", () => {
    const html = board([]);
    expect(html).toContain("Nothing here");
    expect(count(html, ">New task</button>")).toBeGreaterThanOrEqual(1);
    expect(html).toContain("<h1>Tasks</h1>");
    expect(html).not.toContain("<article");
  });

  it("a read task quiet for over a week folds under Older, with Mark all done", () => {
    const old = { last_activity_at: "2026-11-01T10:00:00.000Z", seen_at: "2026-11-01T11:00:00.000Z" };
    const reply = (id: string): SessionActivity => ({
      session_id: id,
      working_on: null,
      queued: 0,
      question: null,
      last_sent: null,
      cut_off: null,
      last_reply: {
        message_id: `r-${id}`,
        text: `Reply of ${id}`,
        files: [],
        at: "2026-11-01T10:00:00.000Z",
        raw: false,
      },
      last_for_user_at: "2026-11-01T10:00:00.000Z",
      run_of: null,
      workflow: null,
    });
    const html = board([s("a", "b1", old), s("b", "b2", old), s("c", "b1", { number: 2 })], {
      ...empty,
      activity: { a: reply("a"), b: reply("b") },
    });
    const finished = column(html, "finished");
    expect(count(finished, "<article")).toBe(3);
    expect(finished).toContain("<details");
    expect(finished).not.toContain("<details open");
    expect(finished).toContain("Older (2)");
    expect(finished).toContain(">Mark all done</button>");
    expect(finished.indexOf("Session 2")).toBeLessThan(finished.indexOf("Older (2)"));
    expect(countOf(finished)).toBe("3");
  });

  it("lays the drawer over the board, with the board's tasks and time", async () => {
    const sessions = [s("m", "b1"), s("f", "b2", { opened_by: "m", status: "working" })];
    const host = document.createElement("div");
    document.body.append(host);
    const dispose = mountView(host, () => {
      const project = useProject();
      onSettled(() => {
        project.bots.replace(bots);
        project.sessions.replace(sessions);
        project.items.replace(itemsOf(sessions));
      });
      return (
        <Board
          paused={false}
          limits={[]}
          onOpen={nothing}
          onBrowser={nothing}
          onEdit={nothing}
          onBack={nothing}
          creation={null}
          onCreate={nothing}
          onCloseCreation={nothing}
          onError={nothing}
          data={{
            ...empty,
            activity: {
              f: {
                session_id: "f",
                working_on: { text: "test", at: "2026-11-20T11:00:00Z" },
                queued: 0,
                question: null,
                last_sent: null,
                cut_off: null,
                last_reply: null,
                last_for_user_at: null,
                run_of: null,
                workflow: null,
              },
            },
          }}
          now={NOW}
        />
      );
    });
    try {
      await interact(() => host.querySelector<HTMLButtonElement>(".task-title")!.click());
      expect(host.querySelectorAll("article.task-card")).toHaveLength(1);
      const drawer = host.querySelector("aside.drawer")!;
      expect(drawer.textContent).toContain("@master");
      expect(drawer.textContent).toContain("@feature");
      expect(drawer.querySelector(".task-state")?.textContent).toContain("1 h");
    } finally {
      dispose();
      host.remove();
    }
  });

  it("says the bots are paused, and offers to resume them", () => {
    expect(board([])).toContain(">Pause all bots</button>");
    const paused = board([], empty, true);
    expect(paused).toContain(">Resume all bots</button>");
    expect(paused).toContain("Bots are paused.");
  });
});
