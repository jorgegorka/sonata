// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { SessionView } from "../api";
import i18n from "../i18n";
import { SessionNameInput } from "./SessionName";

const renameSession = vi.hoisted(() => vi.fn());
vi.mock("../api", () => ({ api: { renameSession } }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const session = (title: string | null): SessionView => ({
  project_id: "default", id: "child", bot_id: "worker", number: 3, title, provider_session_id: null,
  session_config_version: null, opened_by: "task", created_at: "t", last_activity_at: "t", archived_at: null,
  waiting_question_id: null, waiting_options: [], waiting_since: null, open_request_id: null, seen_at: null, status: "idle",
});

let root: Root;
let host: HTMLElement;
const inputOf = () => host.querySelector("input")!;
const setValue = (input: HTMLInputElement, value: string) => act(async () => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
});
const blur = (input: HTMLInputElement) => act(async () => {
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
    root = createRoot(host);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("opens on a generated label and renames only after an edit", async () => {
    await act(async () => {
      root.render(<SessionNameInput session={session(null)} label="Session 3" onDone={() => {}} onError={() => {}} />);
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
    await act(async () => {
      root.render(<SessionNameInput session={session("Release notes")} label="Release notes" onDone={() => {}} onError={() => {}} />);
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
