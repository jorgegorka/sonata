import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { SessionView } from "../api";
import i18n from "./i18n";
import { SessionNameInput } from "./SessionName";

const renameSession = vi.hoisted(() => vi.fn());
vi.mock("../api", () => ({ api: { renameSession } }));

const session = (title: string | null): SessionView => ({
  project_id: "default", id: "child", bot_id: "worker", number: 3, title, provider_session_id: null,
  session_config_version: null, opened_by: "task", created_at: "t", last_activity_at: "t", archived_at: null,
  waiting_question_id: null, waiting_options: [], waiting_since: null, open_request_id: null, seen_at: null, status: "idle",
});

let dispose: () => void;
let host: HTMLElement;
const inputOf = () => host.querySelector("input")!;
const setValue = (input: HTMLInputElement, value: string) => interact(async () => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
});
const blur = (input: HTMLInputElement) => interact(async () => {
  input.focus();
  input.blur();
});

describe("SessionNameInput", () => {
  beforeAll(() => i18n.changeLanguage("en"));
  beforeEach(() => {
    renameSession.mockReset();
    renameSession.mockResolvedValue(null);
    host = document.createElement("div");
    document.body.appendChild(host);

  });
  afterEach(async () => {
    await interact(async () => dispose());
    host.remove();
  });

  it("opens on a generated label and renames only after an edit", async () => {
    await interact(async () => {
      dispose = mountView(host, () => <SessionNameInput session={session(null)} label="Session 3" onDone={() => {}} onError={() => {}} />);
    });
    const input = inputOf();
    expect(input.value).toBe("Session 3");
    await blur(input);
    expect(renameSession).not.toHaveBeenCalled();
    await setValue(input, "Plan");
    await blur(input);
    expect(renameSession).toHaveBeenCalledWith("child", "Plan");
  });

  it("sends an empty name when a custom title is cleared", async () => {
    await interact(async () => {
      dispose = mountView(host, () => <SessionNameInput session={session("Release notes")} label="Release notes" onDone={() => {}} onError={() => {}} />);
    });
    const input = inputOf();
    expect(input.value).toBe("Release notes");
    await blur(input);
    expect(renameSession).not.toHaveBeenCalled();
    await setValue(input, "");
    await blur(input);
    expect(renameSession).toHaveBeenCalledWith("child", "");
  });
});
