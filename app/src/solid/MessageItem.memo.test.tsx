import { createSignal, For } from "solid-js";
import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { beforeAll, describe, expect, it, vi } from "vitest";
import type { Message } from "../api";
import i18n from "./i18n";
import MessageItem from "./MessageItem";

const drawn = vi.hoisted(() => ({ count: 0 }));
vi.mock("./Markdown", () => ({
  Markdown: ({ text }: { text: string }) => {
    drawn.count++;
    return <p>{text}</p>;
  },
}));

const message: Message = {
  id: "m1",
  thread_id: "t1",
  sender: "user",
  recipient: "b1",
  sender_session: null,
  recipient_session: null,
  kind: "text",
  body: "Hello",
  attachments: [],
  system_code: null,
  system_params: null,
  status: "delivered",
  chain_id: "c1",
  hop: 0,
  in_reply_to: null,
  created_at: "2026-11-04T10:00:00.000Z",
  delivered_at: null,
  task_id: null,
  task_name: null,
  task_since: null,
  workflow_mark: null,
  workflow_request: false,
};

describe("a message in a chat", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  it("is not drawn again when its chat draws again with the same message", async () => {
    const host = document.createElement("div");
    const [rows, setRows] = createSignal([message]);
    const onError = () => {};
    const draw = (row: Message) => <MessageItem message={row} senderName="You" mine onError={onError} />;
    const dispose = mountView(host, () => <For each={rows()}>{draw}</For>);
    await interact(() => setRows([message]));
    expect(drawn.count).toBe(1);
    await interact(async () => dispose());
  });
});
