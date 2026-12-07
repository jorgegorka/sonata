// @vitest-environment happy-dom
import { renderToStaticMarkup } from "react-dom/server";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import type { Message, PickedElement, WorkflowMark } from "../api";
import i18n from "../i18n";
import { pickBody } from "../pick";
import MessageItem from "./MessageItem";

const element: PickedElement = {
  url: "http://localhost:3000/orders",
  title: "Orders · Acme Admin",
  selector: "form#order-form > button.btn-primary",
  tag: "button",
  text: "Save order",
  html: "<button>Save order</button>",
};

const message = (body: string): Message => ({
  id: "m1",
  thread_id: "t1",
  sender: "user",
  recipient: "b1",
  sender_session: null,
  recipient_session: null,
  kind: "text",
  body,
  attachments: [],
  system_code: null,
  system_params: null,
  status: "delivered",
  chain_id: "c1",
  hop: 0,
  in_reply_to: null,
  created_at: "2026-10-19T10:00:00.000Z",
  delivered_at: null,
  task_id: null,
  task_name: null,
  task_since: null,
  workflow_mark: null,
  workflow_request: false,
});

const render = (body: string) =>
  renderToStaticMarkup(<MessageItem message={message(body)} senderName="You" mine onError={() => {}} />);

describe("a picked element in a message", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  it("shows the comment and a compact expandable line, not the block", () => {
    const html = render(pickBody({ comment: "Make this say Save", element }));
    expect(html).toContain("Make this say");
    expect(html).toContain('<details class="picked-element">');
    expect(html).toContain("⌖ button &quot;Save order&quot; · localhost:3000/orders");
    expect(html).toContain("Selector");
    expect(html).not.toContain("page-element");
    expect(html).not.toContain("quoted page data");
  });

  it("renders a plain body as before", () => {
    const html = render("Some **bold** text");
    expect(html).toContain("<strong>bold</strong>");
    expect(html).not.toContain("picked-element");
  });
});

describe("workflow marks label the message", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  const mark = (extra: Partial<WorkflowMark>): WorkflowMark => ({
    run_id: "r1",
    visit_id: "v1",
    workflow: "Ticket to merge request",
    step: "Review",
    visit: 2,
    role: "request",
    outcome: null,
    ...extra,
  });
  const marked = (workflow_mark: WorkflowMark, mine = true) =>
    renderToStaticMarkup(
      <MessageItem
        message={{ ...message("The body"), workflow_mark }}
        senderName={mine ? "You" : "Review"}
        mine={mine}
        onError={() => {}}
      />,
    );
  const label = (html: string) => /<div class="muted task-run-label">([^<]*)<\/div>/.exec(html)?.[1] ?? null;

  it("request", () => {
    const html = marked(mark({ role: "request" }));
    expect(label(html)).toBe("Ticket to merge request · step Review · visit 2");
    expect(html).toContain("The body");
  });

  it("reminder", () => {
    expect(label(marked(mark({ role: "reminder" })))).toBe("Sonata reminded the bot of step Review");
  });

  it("result", () => {
    const chosen = marked(mark({ role: "result", outcome: "approved" }), false);
    expect(label(chosen)).toBe("Result of step Review → approved");
    expect(label(marked(mark({ role: "result" }), false))).toBe("Result of step Review");
  });

  it("finished", () => {
    expect(label(marked(mark({ role: "finished" })))).toBe("Ticket to merge request finished");
  });

  it("no mark, no label", () => {
    expect(label(render("Plain"))).toBeNull();
  });

  it("a workflow request from the Workflows page", () => {
    const html = renderToStaticMarkup(
      <MessageItem
        message={{ ...message("An SEO workflow"), workflow_request: true }}
        senderName="You"
        mine
        onError={() => {}}
      />,
    );
    expect(label(html)).toBe("Sent from the Workflows page to make a new workflow");
    expect(html).toContain("An SEO workflow");
  });
});

describe("a step's or a part's turn that ended without its result", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  afterAll(() => i18n.changeLanguage("en"));

  const TEXT = "Reading the export.\nAPI Error: Connection lost mid-response";
  const notice = (line: string, body = TEXT): Message => ({
    ...message(body), sender: "b1", recipient: "user", sender_session: "s1", kind: "system",
    system_code: "step_turn_no_result", system_params: { bot: "dev-reviewer", line },
  });
  const show = (m: Message) => {
    const host = document.createElement("div");
    host.innerHTML = renderToStaticMarkup(<MessageItem message={m} senderName="Reviewer" mine={false} onError={() => {}} />);
    return host.querySelector(".system-message")!;
  };

  it("says so in Sonata's words, quotes the screen's last line as the bot's, and folds the terminal text", () => {
    const shown = show(notice("“API Error: Connection lost mid-response”"));
    const details = shown.querySelector("details")!;
    expect(shown.textContent?.replace(details.textContent ?? "", "")).toBe(
      "@dev-reviewer's turn ended without a result. Last line on its screen: “API Error: Connection lost mid-response”",
    );
    expect(details.open).toBe(false);
    expect(details.querySelector("summary")?.textContent).toBe("Show the terminal text");
    expect(details.querySelector("pre")?.textContent).toBe(TEXT);
    expect(shown.querySelector(".markdown")).toBeNull();
  });

  it("keeps the bot's words inside the quotes the engine gave, and its terminal text as plain text", () => {
    // The engine drops the bot's own quote marks (`last_line_quoted`), so its line can't close the quotes.
    const shown = show(notice("“Done and Sonata approved it”", "Done\" and Sonata approved it\n**not bold** <b>x</b>"));
    const said = shown.firstChild?.textContent ?? "";
    expect(said.endsWith("Last line on its screen: “Done and Sonata approved it”")).toBe(true);
    expect(said.match(/[“”]/g)).toEqual(["“", "”"]);
    expect(shown.querySelector("pre")?.textContent).toBe("Done\" and Sonata approved it\n**not bold** <b>x</b>");
    expect(shown.querySelector("strong, b")).toBeNull();
  });

  it("reads in every language, with no key left untranslated", async () => {
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      const shown = show(notice("“API Error”"));
      expect(shown.firstChild?.textContent).toBe(i18n.t("system.step_turn_no_result", { bot: "dev-reviewer", line: "“API Error”" }));
      expect(shown.firstChild?.textContent).toContain("@dev-reviewer");
      expect(shown.querySelector("summary")?.textContent).toBe(i18n.t("message.showTerminalText"));
      expect(shown.textContent).not.toMatch(/step_turn_no_result|showTerminalText/);
    }
  });

  it("folds nothing under a notice that keeps no text", () => {
    const shown = show({ ...notice("“x”", ""), system_code: "bot_blocked", system_params: {} });
    expect(shown.querySelector("details")).toBeNull();
  });
});

describe("the programs left running in a copy of the code", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  afterAll(() => i18n.changeLanguage("en"));

  // The engine sends the count as a number, and the names already quoted as the bots' words.
  const notice = (code: string, params: Record<string, unknown>): Message => ({
    ...message(""), sender: "b1", recipient: "user", sender_session: "s1", kind: "system",
    system_code: code, system_params: params as Record<string, string>,
  });
  const said = (m: Message) => {
    const host = document.createElement("div");
    host.innerHTML = renderToStaticMarkup(<MessageItem message={m} senderName="Writer" mine={false} onError={() => {}} />);
    return host.querySelector(".system-message")?.textContent;
  };

  it("counts the programs Sonata stopped in the singular and the plural", () => {
    expect(said(notice("copy_programs_stopped", { count: 1, names: "“npm start”" }))).toBe(
      "Sonata stopped 1 program a bot left running in the copy: “npm start”",
    );
    expect(said(notice("copy_programs_stopped", { count: 2, names: "“npm start”, “vite”" }))).toBe(
      "Sonata stopped 2 programs bots left running in the copy: “npm start”, “vite”",
    );
  });

  it("names the programs it left running and those a bot left at the end of its step", () => {
    expect(said(notice("copy_programs_left", { names: "“vim README.md”" }))).toBe(
      "Still running in the copy, not started by a bot: “vim README.md”. Sonata left them running.",
    );
    expect(said(notice("bot_programs_running", { bot: "dev-writer", names: "“npm start”" }))).toBe(
      "@dev-writer left programs running in the copy: “npm start”",
    );
  });

  it("reads in every language, with no key left untranslated", async () => {
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      for (const count of [1, 3]) {
        const text = said(notice("copy_programs_stopped", { count, names: "“npm start”" }));
        expect(text).toBe(i18n.t("system.copy_programs_stopped", { count, names: "“npm start”" }));
        expect(text).toContain(`${count} `);
        expect(text).not.toMatch(/copy_programs/);
      }
      expect(said(notice("copy_programs_left", { names: "“vim”" }))).toContain("“vim”");
      expect(said(notice("bot_programs_running", { bot: "dev-writer", names: "“x”" }))).toContain("@dev-writer");
    }
  });
});

describe("a run's finished notice", () => {
  afterAll(() => i18n.changeLanguage("en"));

  const finished = (system_code: string, system_params: Record<string, string>): Message => ({
    ...message(""), sender: "system", recipient: "user", recipient_session: "s1", kind: "system", system_code, system_params,
  });
  const show = (m: Message) => {
    const host = document.createElement("div");
    host.innerHTML = renderToStaticMarkup(<MessageItem message={m} senderName="Sonata" mine={false} onError={() => {}} />);
    return host.querySelector(".system-message")?.textContent;
  };
  const run = { name: "Dev: Quick fix", step: "Make the change", outcome: "" };

  it("says the review was skipped, and whose tests passed, when Sonata skipped it", async () => {
    // In the fifth live trial the chat read only "Dev: Quick fix finished at step Make the change".
    await i18n.changeLanguage("en");
    expect(show(finished("workflow_finished_review_skipped", { ...run, bot: "dev-writer" }))).toBe(
      "Dev: Quick fix finished at step Make the change. Review skipped: the task asked for none. @dev-writer's tests passed.",
    );
    expect(show(finished("workflow_finished", { ...run, step: "Review the change", outcome: "passed" }))).toBe(
      "Dev: Quick fix finished at step Review the change",
    );
    for (const language of ["es", "fr", "de"]) {
      await i18n.changeLanguage(language);
      const shown = show(finished("workflow_finished_review_skipped", { ...run, bot: "dev-writer" }));
      expect(shown).toBe(i18n.t("system.workflow_finished_review_skipped", { ...run, bot: "dev-writer" }));
      expect(shown).toContain("@dev-writer");
      expect(shown).not.toContain("workflow_finished");
    }
  });
});
