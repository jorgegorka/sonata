import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type UiEvent } from "../api";
import { createProjectStore } from "./stores";

let dispose: () => void, host: HTMLElement, listener: (event: UiEvent) => void;
const read = vi.fn();
const scoped = {
  ...api,
  projectId: "shop",
  listWorkItems: read,
  onUiEvent: async (fn: (event: UiEvent) => void) => {
    listener = fn;
    return () => {};
  },
};
function Probe() {
  const project = createProjectStore(
    "shop",
    (e) => {
      throw e;
    },
    scoped,
  );
  listener = project.receive;
  void project.reloadItems();
  return null;
}
const hear = (event: UiEvent) => interact(async () => listener(event));

beforeEach(async () => {
  read.mockReset().mockResolvedValue([]);
  host = document.createElement("div");
  document.body.append(host);
  await interact(async () => (dispose = mountView(host, () => <Probe />)));
});
afterEach(async () => {
  await interact(async () => dispose());
  host.remove();
});

it("reads the tasks again for its own project's changes and changes that may touch any project, not another project's", async () => {
  const before = read.mock.calls.length;
  await hear({ type: "work_items_changed", project_id: "other" });
  await hear({
    type: "workflow_run_changed",
    project_id: "other",
    run_id: "r9",
    name: "Spec",
    status: "running",
    pause: null,
    step: null,
    session_ids: [],
  });
  await hear({ type: "session_status", project_id: "other", session_id: "s9", bot_id: "b9", status: "working" });
  expect(read).toHaveBeenCalledTimes(before);
  await hear({ type: "work_items_changed", project_id: "shop" });
  expect(read).toHaveBeenCalledTimes(before + 1);
  await hear({ type: "work_items_changed", project_id: null });
  expect(read).toHaveBeenCalledTimes(before + 2);
});
