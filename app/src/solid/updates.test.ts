import { createRoot, createSignal, flush } from "solid-js";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createUpdates, type UpdateState } from "./updates";

const bridge = vi.hoisted(() => ({
  invoke: vi.fn(),
  listeners: new Set<(event: { payload: UpdateState }) => void>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: bridge.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_name: string, handler: (event: { payload: UpdateState }) => void) => {
    bridge.listeners.add(handler); return () => bridge.listeners.delete(handler);
  },
}));
const idle: UpdateState = { revision: 0, phase: "idle", version: null, installation: null, downloaded: 0, total: null };
const settle = async () => { flush(); await new Promise(resolve => setTimeout(resolve, 0)); flush(); };
function mount() {
  return createRoot(dispose => {
    const [loaded, setLoaded] = createSignal(false);
    const state = createUpdates(loaded);
    return { dispose, state, setLoaded };
  });
}
let view: ReturnType<typeof mount>;
beforeEach(() => {
  bridge.invoke.mockReset().mockResolvedValue(idle);
  view = mount();
});
afterEach(() => {
  view.dispose();
  expect(bridge.listeners.size).toBe(0);
});

it("waits for settings and keeps one listener through StrictMode", async () => {
  await settle();
  expect(bridge.invoke).not.toHaveBeenCalled();
  view.setLoaded(true); await settle();
  expect(bridge.listeners.size).toBe(1);
  view.setLoaded(true); await settle();
  expect(bridge.invoke.mock.calls.filter(([name]) => name === "check_startup_update")).toHaveLength(1);
});

it("does not replace a newer event with an older startup response", async () => {
  let finish!: (state: UpdateState) => void;
  bridge.invoke.mockImplementation((name: string) => name === "check_startup_update"
    ? new Promise<UpdateState>(resolve => { finish = resolve; }) : Promise.resolve(idle));
  view.setLoaded(true); await settle();
  bridge.listeners.forEach(handler => handler({ payload: { ...idle, revision: 3, phase: "dismissed" } }));
  finish({ ...idle, revision: 2, phase: "available", version: "1.2.0" });
  await settle();
  expect(view.state()?.phase).toBe("dismissed");
});

it("remounting observes the backend's dismissed state", async () => {
  bridge.invoke.mockResolvedValue({ ...idle, revision: 5, phase: "dismissed" });
  view.setLoaded(true); await settle();
  expect(view.state()?.phase).toBe("dismissed");
  view.dispose();
  expect(bridge.listeners.size).toBe(0);
  view = mount(); view.setLoaded(true); await settle();
  expect(view.state()?.phase).toBe("dismissed");
});
