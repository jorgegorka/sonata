// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { BotView, Message, SessionView } from "../api";
import { EMPTY_DRAFT } from "../drafts";
import i18n from "../i18n";
import type { Proposal } from "../proposals";
import Chat from "./Chat";
import MessageItem from "./MessageItem";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: async () => true, open: async () => null }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const bot: BotView = { project_id: "default", id: "b1", handle: "master", display_name: "Master", color: "#4f46e5",
  provider: "claude", model: null, instructions: "", config_version: 1, skill_ids: [], created_at: "t", updated_at: "t", status: "idle" };
const session: SessionView = { project_id: "default", id: "m", bot_id: "b1", number: 1, title: null, provider_session_id: null,
  session_config_version: null, opened_by: null, created_at: "2026-12-06T09:00:00.000Z", last_activity_at: "2026-12-06T10:00:00.000Z",
  archived_at: null, waiting_question_id: null, waiting_options: [], waiting_since: null, open_request_id: null, seen_at: null, status: "idle" };
const WHY = "It adds a screen and a **setting**, so the spec is worth agreeing first.";
const suggested: Message = {
  id: "card", thread_id: "t1", sender: "b1", recipient: "user", sender_session: "m", recipient_session: null, kind: "system", body: "",
  attachments: [{ name: "mockup.png", path: "/data/result-evidence/01/mockup.png", sha256: "abc" }],
  system_code: "delivery_proposal",
  system_params: { title: "Export notes as CSV", workflow: "Dev: Feature", why: WHY, request: "Let people export their notes as CSV.", proposed_by: "b1" },
  status: "delivered", chain_id: "c1", hop: 1, in_reply_to: "ask", created_at: "2026-12-06T10:00:00.000Z", delivered_at: null,
  task_id: null, task_name: null, task_since: null, workflow_mark: null, workflow_request: false,
};
const expected: Proposal = { title: "Export notes as CSV", workflow: "Dev: Feature", why: WHY,
  request: "Let people export their notes as CSV.", files: ["/data/result-evidence/01/mockup.png"], bot: "master" };

let root: Root, host: HTMLElement;
async function mount(node: ReactNode) {
  host = document.createElement("div"); document.body.append(host); root = createRoot(host);
  await act(async () => root.render(node));
}
const card = () => host.querySelector<HTMLElement>(".proposal-card")!;
const review = () => [...card().querySelectorAll("button")].find((b) => b.textContent === "Review and create");
const chat = (onProposal?: (proposal: Proposal) => void) => <Chat bot={bot} session={session} label="Session 1" cascade={0}
  onSent={() => {}} onRemoved={() => {}} onArchive={async () => {}} focusComposer={false} messages={[suggested]} onError={() => {}}
  onEdit={() => {}} draft={EMPTY_DRAFT} onDraftChange={() => {}} browserOpen={false} onToggleBrowser={() => {}} onProposal={onProposal} />;

describe("a task a bot suggested in the chat", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

  it("shows the title, the suggested workflow, the bot's reason and the files as a card", async () => {
    await mount(chat(() => {}));
    expect(card().getAttribute("aria-label")).toBe("Suggested task: Export notes as CSV (Dev: Feature)");
    expect(card().querySelector(".proposal-title")?.textContent).toBe("Export notes as CSV");
    expect(card().textContent).toContain("Suggested: Dev: Feature");
    expect(card().querySelector(".proposal-files")?.textContent).toBe("mockup.png");
    expect(host.querySelector(".system-message")).toBeNull();
  });

  it("marks the reason as the bot's and shows it as plain text", async () => {
    await mount(chat(() => {}));
    const why = card().querySelector(".proposal-why")!;
    expect(why.textContent).toBe(`Why @master suggests it${WHY}`);
    expect(why.querySelector("strong")).toBeNull();
    expect(card().closest(".message.mine")).toBeNull();
    expect(card().textContent).not.toContain("You");
  });

  it("opens a filled-in task form each time Review and create is pressed, and creates nothing itself", async () => {
    const opened: Proposal[] = [];
    await mount(chat((proposal) => opened.push(proposal)));
    await act(async () => review()!.click());
    await act(async () => review()!.click());
    expect(opened).toEqual([expected, expected]);
    expect(card()).not.toBeNull();
  });

  it("shows the review the bot suggests beside its reason, as the bot's, and passes it to the task form", async () => {
    const opened: Proposal[] = [];
    const none = { ...suggested, system_params: { ...suggested.system_params, review: "none" } };
    await mount(<MessageItem message={none} senderName="Master" senderHandle="master" mine={false} onError={() => {}}
      onProposal={(proposal) => opened.push(proposal)} />);
    expect(card().querySelector(".proposal-review")?.textContent).toBe("@master suggests: No review");
    await act(async () => review()!.click());
    expect(opened).toEqual([{ ...expected, review: "none" }]);
  });

  it("shows no suggested review when the bot suggested none", async () => {
    await mount(chat(() => {}));
    expect(card().querySelector(".proposal-review")).toBeNull();
  });

  it("has no button where the chat can only be read", async () => {
    await mount(<MessageItem message={suggested} senderName="Master" senderHandle="master" mine={false} onError={() => {}} readOnly
      onProposal={() => {}} />);
    expect(card().textContent).toContain("Suggested: Dev: Feature");
    expect(review()).toBeUndefined();
  });
});
