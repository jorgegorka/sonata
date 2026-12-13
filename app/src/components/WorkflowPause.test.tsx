// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { ApprovalView, DecisionView, IndependenceNow, Message, PauseReason, RunGlance } from "../api";
import i18n from "../i18n";
import WorkflowPause from "./WorkflowPause";

const tauri = vi.hoisted(() => ({
  invoked: [] as [string, unknown][],
  messages: [] as unknown[],
  refusal: null as unknown,
  confirm: true,
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: () => Promise.resolve(tauri.confirm) }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args: unknown) => {
    tauri.invoked.push([command, args]);
    if (command === "get_session_messages") return Promise.resolve(tauri.messages);
    return tauri.refusal === null ? Promise.resolve(null) : Promise.reject(tauri.refusal);
  },
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const paused = (pause: PauseReason, extra: Partial<RunGlance> = {}): RunGlance => ({
  run_id: "r1",
  name: "Spec and build",
  status: "paused",
  step: "Review spec",
  handle: "reviewer",
  visit: 3,
  pause,
  outcomes: [],
  holder: "s-write",
  gated: false,
  round: null,
  independence: null,
  approval: null,
  decision: null,
  role: null,
  send_back: null,
  ...extra,
});

const approvalOf = (extra: Partial<ApprovalView> = {}): ApprovalView => ({
  approval_id: "a1",
  step: "Approve spec",
  instructions: "Check the scope and the open questions.",
  request_message_id: "m-request",
  artifacts: [
    { name: "spec.md", sha256: "1a2b" },
    { name: "scope.md", sha256: "3c4d" },
  ],
  changed: [],
  removed: [],
  source_step: "Write spec",
  result_message_id: "m-result",
  ...extra,
});
const approval = (extra: Partial<ApprovalView> = {}) =>
  paused({ kind: "approval", step_id: "approve" }, { step: "Approve spec", handle: null, approval: approvalOf(extra) });

const decisionOf = (extra: Partial<DecisionView> = {}): DecisionView => ({
  decision_id: "d1",
  step: "Review spec",
  handle: "reviewer",
  question: "Should deleted notes be recoverable?",
  options: ["Keep them 30 days", "Delete at once"],
  result_message_id: "m-result",
  ...extra,
});
const decision = () =>
  paused({ kind: "decision", step_id: "review", decision_id: "d1" }, { holder: "s-review", decision: decisionOf() });

const message = (id: string, body: string, extra: Partial<Message> = {}): Message => ({
  id,
  thread_id: "th",
  sender: "b-writer",
  recipient: "user",
  sender_session: "s-write",
  recipient_session: null,
  kind: "text",
  body,
  attachments: [],
  system_code: null,
  system_params: null,
  status: "delivered",
  chain_id: "c",
  hop: 0,
  in_reply_to: null,
  created_at: "t",
  delivered_at: null,
  task_id: null,
  task_name: null,
  task_since: null,
  workflow_mark: null,
  workflow_request: false,
  ...extra,
});
const mark = (role: "request" | "result", step: string) => ({
  run_id: "r1",
  visit_id: "v1",
  workflow: "Spec and build",
  step,
  visit: 1,
  role,
  outcome: null,
});

describe("a paused run's block", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  const onError = vi.fn();
  let host: HTMLElement;
  let root: Root;
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    tauri.invoked = [];
    tauri.messages = [];
    tauri.refusal = null;
    tauri.confirm = true;
    onError.mockReset();
  });

  async function mount(glance: RunGlance, headline = true) {
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    await act(async () => root.render(<WorkflowPause glance={glance} onError={onError} headline={headline} />));
  }
  const buttons = () => Array.from(host.querySelectorAll<HTMLButtonElement>("button"));
  const button = (label: string) => {
    const found = buttons().find((b) => b.textContent === label);
    expect(found, label).toBeDefined();
    return found!;
  };
  const press = (label: string) => act(async () => button(label).dispatchEvent(new MouseEvent("click", { bubbles: true })));
  const box = (label: string) => {
    const found = host.querySelector<HTMLTextAreaElement>(`textarea[aria-label="${label}"]`);
    expect(found, label).not.toBeNull();
    return found!;
  };
  const type = (label: string, text: string) =>
    act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(box(label), text);
      box(label).dispatchEvent(new Event("input", { bubbles: true }));
    });
  const actions = () => tauri.invoked.filter(([command]) => command !== "get_session_messages");

  describe("an approval", () => {
    it("puts inferred requirements before files and keeps one approval", async () => {
      await mount(approval({inferred:["R2 — Filtered rows"]}));
      expect(host.textContent).toContain("Inferred requirements");
      expect(host.textContent!.indexOf("R2 — Filtered rows")).toBeLessThan(host.textContent!.indexOf("Files to check"));
      expect(buttons().filter(b => b.textContent === "Approve")).toHaveLength(1);
    });
    it("names the step, lists the files to check and what to check, then Approve, Request changes and Stop", async () => {
      await mount(approval());
      expect(host.textContent).toContain("Needs your approval: Approve spec");
      expect(host.textContent).toContain("Files to check");
      expect(host.textContent).toContain("Check the scope and the open questions.");
      expect(host.textContent).not.toContain("Changed since you approved it");
      expect(buttons().map((b) => b.textContent)).toEqual([
        "spec.md",
        "scope.md",
        "Approve",
        "Request changes",
        "Stop the run",
      ]);
    });

    it("opens each file by its place among the request's attachments", async () => {
      await mount(approval({ artifacts: [{ name: "spec.md", sha256: "1a" }, { name: "run.sh", sha256: "2b" }] }));
      await press("run.sh");
      await press("spec.md");
      expect(actions()).toEqual([
        ["open_attachment", { messageId: "m-request", index: 1, reveal: true }],
        ["open_attachment", { messageId: "m-request", index: 0, reveal: false }],
      ]);
    });

    it("approves with an optional note", async () => {
      await mount(approval());
      await press("Approve");
      await type("Add a note, or say what should change…", "  Ship it.  ");
      await press("Approve");
      expect(actions()).toEqual([
        ["answer_approval", { runId: "r1", approvalId: "a1", answer: "approved", comment: null }],
        ["answer_approval", { runId: "r1", approvalId: "a1", answer: "approved", comment: "Ship it." }],
      ]);
    });

    it("requests changes only with a note that says what should change", async () => {
      await mount(approval());
      expect(button("Request changes").disabled).toBe(true);
      expect(button("Request changes").title).toBe("To request changes, say what should change first.");
      await type("Add a note, or say what should change…", "   ");
      expect(button("Request changes").disabled).toBe(true);
      await type("Add a note, or say what should change…", "Cut the export section.");
      expect(button("Request changes").disabled).toBe(false);
      await press("Request changes");
      expect(actions()).toEqual([
        [
          "answer_approval",
          { runId: "r1", approvalId: "a1", answer: "changes_requested", comment: "Cut the export section." },
        ],
      ]);
    });

    it("says which approved files changed when it asks again", async () => {
      await mount(approval({ changed: ["spec.md"] }));
      expect(host.textContent).toContain("Changed since you approved it: spec.md");
    });

    it("names each approved file removed from the code when it asks again", async () => {
      await mount(approval({ artifacts: [{ name: "scope.md", sha256: "3c4d" }], removed: ["spec.md", "api.md"] }));
      const lines = Array.from(host.querySelectorAll(".workflow-changed")).map((p) => p.textContent);
      expect(lines).toEqual(["spec.md was removed from the code.", "api.md was removed from the code."]);
      expect(host.textContent).not.toContain("Changed since you approved it");
      expect(buttons().map((b) => b.textContent)).toEqual(["scope.md", "Approve", "Request changes", "Stop the run"]);
    });

    it("names a removed file beside the changed ones, in the user's language", async () => {
      await i18n.changeLanguage("es");
      try {
        await mount(approval({ changed: ["scope.md"], removed: ["spec.md"] }));
        expect(host.textContent).toContain("Cambió desde que lo aprobaste: scope.md");
        expect(host.textContent).toContain("spec.md se eliminó del código.");
      } finally {
        await i18n.changeLanguage("en");
      }
    });

    it("shows the result to approve, found by its id, when it has no files", async () => {
      tauri.messages = [
        message("m-old", "An older draft.", { workflow_mark: mark("result", "Write spec") }),
        message("m-prompt", "Write the spec.", { workflow_mark: mark("request", "Write spec") }),
        message("m-result", "Notes are kept for 30 days after deletion.", { workflow_mark: mark("result", "Write spec") }),
        message("m-other", "Another step's result in this chat.", { workflow_mark: mark("result", "Review spec") }),
        message("m-request", "", { kind: "system", system_code: "workflow_approval_requested" }),
        message("m-later", "Something later.", { workflow_mark: mark("result", "Write spec") }),
      ];
      await mount(approval({ artifacts: [] }));
      expect(tauri.invoked).toContainEqual(["get_session_messages", { sessionId: "s-write" }]);
      expect(host.textContent).toContain("The result to approve");
      expect(host.textContent).toContain("Notes are kept for 30 days after deletion.");
      expect(host.textContent).not.toContain("Another step's result in this chat.");
      expect(host.textContent).not.toContain("An older draft.");
      expect(host.textContent).not.toContain("Files to check");
    });

    it("shows no result text when the approval names no result, without reading the chat", async () => {
      tauri.messages = [message("m-result", "A result the chat still has.", { workflow_mark: mark("result", "Write spec") })];
      await mount(approval({ artifacts: [], result_message_id: null }));
      expect(tauri.invoked.filter(([command]) => command === "get_session_messages")).toEqual([]);
      expect(host.textContent).not.toContain("The result to approve");
      expect(host.textContent).not.toContain("A result the chat still has.");
    });
  });

  describe("a decision", () => {
    it("asks the question with one button per option, another answer, and the bot's result under Why", async () => {
      tauri.messages = [message("m-result", "Users asked for an undo; storage is cheap.")];
      await mount(decision());
      expect(host.textContent).toContain("Review spec needs your decision");
      expect(host.textContent).toContain("Should deleted notes be recoverable?");
      expect(buttons().map((b) => b.textContent)).toEqual(["Keep them 30 days", "Delete at once", "Answer", "Stop the run"]);
      expect(button("Answer").disabled).toBe(true);
      expect(host.querySelector("details summary")?.textContent).toBe("Why");
      expect(tauri.invoked).toContainEqual(["get_session_messages", { sessionId: "s-review" }]);
      expect(host.querySelector("details")?.textContent).toContain("Users asked for an undo; storage is cheap.");
    });

    it("answers with the option pressed", async () => {
      await mount(decision());
      await press("Delete at once");
      expect(actions()).toEqual([["answer_decision", { runId: "r1", decisionId: "d1", answer: "Delete at once" }]]);
    });

    it("answers with the user's own words", async () => {
      await mount(decision());
      await type("Other answer…", "  Keep them a week.  ");
      expect(button("Answer").disabled).toBe(false);
      await press("Answer");
      expect(actions()).toEqual([["answer_decision", { runId: "r1", decisionId: "d1", answer: "Keep them a week." }]]);
    });
  });

  describe("used-up review rounds", () => {
    const rounds = () =>
      paused(
        { kind: "review_rounds", step_id: "review", rounds: 3 },
        { gated: true, round: { step: "Review spec", round: 3, max: 3 } },
      );

    it("keeps a mandatory review open until another round or a stop", async () => {
      await mount({ ...rounds(), mandatory_review: true });
      expect(buttons().map((b) => b.textContent)).toEqual(["Another round", "Stop the run"]);
    });

    it("offers another round, going on anyway and stopping", async () => {
      await mount(rounds());
      expect(host.textContent).toContain("Changes requested, round 3 of 3. The reviewer still asks for changes.");
      expect(buttons().map((b) => b.textContent)).toEqual(["Another round", "Continue anyway", "Stop the run"]);
      await press("Another round");
      expect(actions()).toEqual([["another_round", { runId: "r1" }]]);
    });

    it("goes on anyway only with a note that says why", async () => {
      await mount(rounds());
      await press("Continue anyway");
      expect(actions()).toEqual([]);
      expect(buttons().map((b) => b.textContent)).toEqual(["Another round", "Stop the run", "Continue anyway"]);
      expect(button("Continue anyway").disabled).toBe(true);
      await type("Say why the work can go on…", "The intro is fine as it is.");
      await press("Continue anyway");
      expect(actions()).toEqual([["continue_anyway", { runId: "r1", note: "The intro is fine as it is." }]]);
    });
  });

  describe("a verdict without an arrow", () => {
    const blocked = () =>
      paused(
        { kind: "verdict", step_id: "impl", verdict: "blocked" },
        { step: "Implement", handle: "writer", gated: true },
      );

    it("names the verdict and asks the bot again, with an optional note", async () => {
      await mount(blocked());
      expect(host.textContent).toContain("Implement reported Blocked");
      expect(buttons().map((b) => b.textContent)).toEqual(["Ask @writer to try again", "Stop the run"]);
      await press("Ask @writer to try again");
      await type("Add a note for @writer (optional)…", "The staging database is back.");
      await press("Ask @writer to try again");
      expect(actions()).toEqual([
        ["retry_step", { runId: "r1", note: null }],
        ["retry_step", { runId: "r1", note: "The staging database is back." }],
      ]);
    });

    it("uses the user's language for the verdict", async () => {
      await i18n.changeLanguage("es");
      try {
        await mount(blocked());
        expect(host.textContent).toContain("Implement informó el veredicto Bloqueado");
      } finally {
        await i18n.changeLanguage("en");
      }
    });

    describe("after an approval", () => {
      const afterApproval = () => ({ ...blocked(), send_back: { step: "Write spec", handle: "writer" } });

      it("offers to send the work back to the step the approval sends changes to", async () => {
        await mount(afterApproval());
        expect(buttons().map((b) => b.textContent)).toEqual([
          "Ask @writer to try again",
          "Send back to Write spec (@writer)",
          "Stop the run",
        ]);
        expect(box("Add a note for @writer, or say what should change…")).toBeDefined();
      });

      it("sends the work back only with a note that says what should change", async () => {
        await mount(afterApproval());
        expect(button("Send back to Write spec (@writer)").disabled).toBe(true);
        expect(button("Send back to Write spec (@writer)").title).toBe("To send it back, say what should change first.");
        await type("Add a note for @writer, or say what should change…", "   ");
        expect(button("Send back to Write spec (@writer)").disabled).toBe(true);
        await type("Add a note for @writer, or say what should change…", "  Make the export optional.  ");
        expect(button("Send back to Write spec (@writer)").disabled).toBe(false);
        await press("Send back to Write spec (@writer)");
        expect(actions()).toEqual([["send_back", { runId: "r1", note: "Make the export optional." }]]);
      });

      it("still asks the bot again, with the note when there is one", async () => {
        await mount(afterApproval());
        await press("Ask @writer to try again");
        await type("Add a note for @writer, or say what should change…", "The database is back.");
        await press("Ask @writer to try again");
        expect(actions()).toEqual([
          ["retry_step", { runId: "r1", note: null }],
          ["retry_step", { runId: "r1", note: "The database is back." }],
        ]);
      });

      it("hands a refusal to onError", async () => {
        tauri.refusal = { code: "workflowNothingToSendBack", params: {} };
        await mount(afterApproval());
        await type("Add a note for @writer, or say what should change…", "Make the export optional.");
        await press("Send back to Write spec (@writer)");
        expect(onError).toHaveBeenCalledWith({ code: "workflowNothingToSendBack", params: {} });
      });
    });
  });

  /** Only an earlier version of Sonata paused a run on two steps' AI companies: Check again goes on with it. */
  describe("two steps on one AI company", () => {
    const anthropic: IndependenceNow = { kind: "same_company", vendor: "Anthropic" };
    const pair = (now: IndependenceNow) =>
      paused(
        { kind: "not_independent", step_id: "review", other_step_id: "write" },
        {
          step: "Review",
          independence: { step: "Review", other: "Write", bot: "reviewer", other_bot: "writer", now },
        },
      );

    it("says an earlier version paused it on one company, checks again and stops", async () => {
      await mount(pair(anthropic));
      expect(host.textContent).toContain(
        "An earlier version of Sonata paused Review because it and Write both use Anthropic. Sonata no longer waits for this: choose Check again to go on.",
      );
      expect(buttons().map((b) => b.textContent)).toEqual(["Check again", "Stop the run"]);
      await press("Check again");
      await press("Stop the run");
      expect(actions()).toEqual([
        ["retry_step", { runId: "r1", note: null }],
        ["stop_run", { runId: "r1" }],
      ]);
    });

    it("names the bot whose company it couldn't tell, and checks again", async () => {
      await mount(pair({ kind: "unknown", bot: "reviewer" }));
      expect(host.textContent).toContain(
        "An earlier version of Sonata paused Review because it couldn't tell which AI company @reviewer uses for Review and Write.",
      );
      expect(buttons().map((b) => b.textContent)).toEqual(["Check again", "Stop the run"]);
      await press("Check again");
      expect(actions()).toEqual([["retry_step", { runId: "r1", note: null }]]);
    });

    it("says when the bots use different companies now, and offers Check again", async () => {
      await mount(pair({ kind: "fixed" }));
      expect(host.textContent).toContain("Review and Write now use different AI companies. Choose Check again to go on.");
      expect(host.textContent).not.toContain("Change one of the bots");
      expect(buttons().map((b) => b.textContent)).toEqual(["Check again", "Stop the run"]);
    });

    describe("when a bot of the pair was removed", () => {
      const gone = (removed: { bot?: string; other_bot?: string }, role: RunGlance["role"] = null) =>
        paused(
          { kind: "not_independent", step_id: "review", other_step_id: "write" },
          {
            step: "Review",
            role,
            independence: {
              step: "Review",
              other: "Write",
              bot: "reviewer",
              other_bot: "writer",
              now: { kind: "unknown", bot: "" },
              ...removed,
            },
          },
        );

      it("offers only Stop when the paused step's own bot is gone and no Delivery role gives it another", async () => {
        await mount(gone({ bot: "" }));
        expect(host.textContent).toContain(
          "The bot for Review was removed, so this run can't go on. Stop it, then start the task again once Review has a bot.",
        );
        expect(buttons().map((b) => b.textContent)).toEqual(["Stop the run"]);
      });

      it("asks for another bot in Delivery setup and checks again when the paused step takes its bot from a role", async () => {
        await mount(gone({ bot: "" }, "reviewer"));
        expect(host.textContent).toContain(
          "The bot chosen for “Reviews the code” was removed. Choose another in Delivery setup, then Check again.",
        );
        expect(buttons().map((b) => b.textContent)).toEqual(["Check again", "Stop the run"]);
        await press("Check again");
        expect(actions()).toEqual([["retry_step", { runId: "r1", note: null }]]);
      });

      it("checks again when the other step's bot is gone, since the paused step still has its own", async () => {
        await mount(gone({ other_bot: "" }, "reviewer"));
        expect(host.textContent).toContain(
          "An earlier version of Sonata paused Review over the AI companies of its bots. Sonata no longer waits for this: choose Check again to go on.",
        );
        expect(host.textContent).not.toContain("can't go on");
        expect(buttons().map((b) => b.textContent)).toEqual(["Check again", "Stop the run"]);
        await press("Check again");
        expect(actions()).toEqual([["retry_step", { runId: "r1", note: null }]]);
      });
    });

    it("hands a refusal to onError", async () => {
      const refusal = { code: "workflowRunNotPaused", params: {} };
      tauri.refusal = refusal;
      await mount(pair(anthropic));
      await press("Check again");
      expect(onError).toHaveBeenCalledWith(refusal);
      expect(button("Check again").disabled).toBe(false);
    });
  });

  describe("a step whose bot was removed", () => {
    const missing = (role: RunGlance["role"]) =>
      paused({ kind: "bot_missing", step_id: "write" }, { step: "Write", handle: null, role });

    it("says what to do when the step takes its bot from Delivery setup, and checks again with the bot its role has now", async () => {
      await mount(missing("writer"));
      expect(host.textContent).toContain(
        "The bot chosen for “Writes the code” was removed. Choose another in Delivery setup, then Check again.",
      );
      expect(buttons().map((b) => b.textContent)).toEqual(["Check again", "Stop the run"]);
      await press("Check again");
      expect(actions()).toEqual([["retry_step", { runId: "r1", note: null }]]);
    });

    it("offers no Check again for a step with its own bot", async () => {
      await mount(missing(null));
      expect(host.textContent).toContain("Step Write has no bot");
      expect(buttons().map((b) => b.textContent)).toEqual(["Stop the run"]);
    });

    it("hands a refusal of Check again to onError", async () => {
      const refusal = { code: "deliveryRoleNotSet", params: { role: "writer" } };
      tauri.refusal = refusal;
      await mount(missing("writer"));
      await press("Check again");
      expect(onError).toHaveBeenCalledWith(refusal);
      expect(button("Check again").disabled).toBe(false);
    });
  });

  it("hides Go on and the outcomes when the step reports a verdict", async () => {
    await mount(paused({ kind: "no_result", step_id: "review" }, { gated: true, outcomes: ["passed", "changes_needed"] }));
    expect(host.textContent).toContain("Review spec ended without choosing an outcome");
    expect(buttons().map((b) => b.textContent)).toEqual(["Remind @reviewer", "Stop the run"]);
  });

  it("leaves the headline to a host that already shows it", async () => {
    await mount(approval(), false);
    expect(host.textContent).not.toContain("Needs your approval");
    expect(buttons().map((b) => b.textContent)).toContain("Approve");
  });
});
