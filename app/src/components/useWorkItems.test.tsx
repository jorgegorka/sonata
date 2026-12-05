// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type UiEvent } from "../api";
import { ProjectApiContext } from "../projectContext";
import { useWorkItems } from "./useWorkItems";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root, host: HTMLElement, listener: (event: UiEvent) => void;
const read = vi.fn();
const scoped = { ...api, projectId: "shop", listWorkItems: read, onUiEvent: async (fn: (event: UiEvent) => void) => { listener = fn; return () => {}; } };
function Probe() { useWorkItems(); return null; }
const hear = (event: UiEvent) => act(async () => listener(event));

beforeEach(async () => {
  read.mockReset().mockResolvedValue([]);
  host = document.createElement("div"); document.body.append(host); root = createRoot(host);
  await act(async () => root.render(<ProjectApiContext.Provider value={scoped}><Probe /></ProjectApiContext.Provider>));
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it("reads the tasks again for its own project's changes and changes that may touch any project, not another project's", async () => {
  const before = read.mock.calls.length;
  await hear({ type: "work_items_changed", project_id: "other" });
  await hear({ type: "workflow_run_changed", project_id: "other", run_id: "r9", name: "Spec", status: "running", pause: null, step: null, session_ids: [] });
  await hear({ type: "session_status", project_id: "other", session_id: "s9", bot_id: "b9", status: "working" });
  expect(read).toHaveBeenCalledTimes(before);
  await hear({ type: "work_items_changed", project_id: "shop" });
  expect(read).toHaveBeenCalledTimes(before + 1);
  await hear({ type: "work_items_changed", project_id: null });
  expect(read).toHaveBeenCalledTimes(before + 2);
});
