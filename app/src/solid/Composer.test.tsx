import { interact, mountView } from "./testing";
import { createSignal } from "solid-js";
// @vitest-environment happy-dom
import { beforeAll, describe, expect, it, vi } from "vitest";
import type { BotView, SessionView } from "../api";
import { EMPTY_DRAFT } from "../drafts";
import i18n from "./i18n";
import Composer from "./Composer";

const tauri = vi.hoisted(() => ({ invoked: [] as string[] }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string) => {
    tauri.invoked.push(command);
    return Promise.resolve(null);
  },
}));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: () => Promise.resolve(() => {}) }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: () => Promise.resolve(null) }));


const bot = { id: "b1", handle: "feature", display_name: "Feature" } as BotView;
const started = { id: "s9", bot_id: "b1" } as SessionView;

describe("the composer's send", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  it("a send override is used and its session passed on", async () => {
    const send = vi.fn((_body: string, _files: string[]) => Promise.resolve(started));
    const onSent = vi.fn();
    function Wrapper() {
      const [draft, setDraft] = createSignal({ ...EMPTY_DRAFT, files: ["/tmp/ticket.md"] });
      return (
        <Composer
          bot={bot}
          sessionId={null}
          onSent={onSent}
          autoFocus={false}
          draft={draft()}
          onDraftChange={setDraft}
          onError={() => {}}
          options={[]}
          send={send}
          placeholder="Write the request for Ticket to merge request…"
        />
      );
    }
    const host = document.createElement("div");
    document.body.appendChild(host);
    let dispose!: () => void;
    await interact(async () => dispose = mountView(host, () => <Wrapper />));
    const box = host.querySelector("textarea")!;
    expect(box.getAttribute("placeholder")).toBe("Write the request for Ticket to merge request…");
    await interact(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(box, "TASK-1234");
      box.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await interact(async () => {
      box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    });
    expect(send).toHaveBeenCalledWith("TASK-1234", ["/tmp/ticket.md"]);
    expect(tauri.invoked).not.toContain("send_message");
    expect(onSent).toHaveBeenCalledWith(started);
    expect(box.value).toBe("");
    await interact(async () => dispose());
    host.remove();
  });
});

it("keeps a later draft during a failed concurrent send and restores the last failed attachment", async () => {
  const failures: ((e: unknown) => void)[] = [];
  const fail = vi.fn();
  const send = vi.fn(() => new Promise<SessionView>((_, reject) => failures.push(reject)));
  function Wrapper() {
    const [draft, setDraft] = createSignal({text:"first",files:["one.txt"]});
    return <Composer sessionId="s" draft={draft()} onDraftChange={setDraft} options={["Yes"]}
      autoFocus={false} bot={bot} onSent={() => {}} send={send} onError={fail} />;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const dispose = mountView(host, () => <Wrapper />);
  const box = host.querySelector("textarea")!;
  const enter = () => box.dispatchEvent(new KeyboardEvent("keydown", {key:"Enter",bubbles:true,cancelable:true}));
  const type = (text:string) => { box.value=text; box.dispatchEvent(new Event("input",{bubbles:true})); };
  try {
    await interact(enter);
    expect(send).toHaveBeenCalledWith("first", ["one.txt"]);
    await interact(() => type("second"));
    await interact(enter);
    expect(send).toHaveBeenCalledTimes(2);
    await interact(() => type("third"));
    await interact(() => failures[1](Error("failed")));
    expect(box.value).toBe("third");
    expect(host.querySelector<HTMLButtonElement>(".answer-options button")?.disabled).toBe(true);
    await interact(() => type(""));
    await interact(() => failures[0](Error("failed")));
    expect(box.value).toBe("first");
    expect(host.querySelector(".pending-files")?.textContent).toContain("one.txt");
    expect(fail).toHaveBeenCalledTimes(2);
  } finally { dispose(); host.remove(); }
});
