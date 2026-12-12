import { afterEach, expect, it, vi } from "vitest";
import { createSignal, flush } from "solid-js";
import { api } from "../api";
import { initialBrowser } from "../browser";
import { mountView, interact } from "./testing";
import TerminalView from "./TerminalView";
import BrowserPanel from "./BrowserPanel";

const terminal = vi.hoisted(() => ({ open: vi.fn(), reset: vi.fn(), write: vi.fn(), dispose: vi.fn(), options: {} }));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    constructor() {
      return terminal;
    }
  },
}));
afterEach(() => {
  vi.restoreAllMocks();
});

it("ignores a late browser show and cancels resize observation after closing", async () => {
  const { promise, resolve } = deferred<{url:string; title:string; loading:boolean}>();
  const show = vi.spyOn(api, "browserShow").mockReturnValue(promise);
  const place = vi.spyOn(api, "browserPlace").mockResolvedValue();
  const host = document.createElement("div");
  const page = vi.fn();
  const dispose = mountView(host, () => (
    <BrowserPanel
      state={{ ...initialBrowser(null), open: true }}
      onPage={page}
      onShown={vi.fn()}
      onClose={vi.fn()}
      onStalled={vi.fn()}
      onResize={vi.fn()}
      onError={vi.fn()}
      picking={false}
      pickAvailable={false}
      onPick={vi.fn()}
    />
  ));
  expect(show).toHaveBeenCalledOnce();
  window.dispatchEvent(new Event("resize"));
  expect(place).toHaveBeenCalledOnce();
  dispose();
  await interact(() => resolve({url:"https://example.org", title:"new",loading:false}));
  window.dispatchEvent(new Event("resize"));
  expect(place).toHaveBeenCalledOnce();
  expect(page).not.toHaveBeenCalled();
});

it("disposes the terminal and ignores stale screens when switching sessions", async () => {
  const first = deferred<string>();
  const read = vi.spyOn(api, "sessionTerminal").mockReturnValueOnce(first.promise).mockResolvedValue("next");
  const [id, select] = createSignal("first");
  const host = document.createElement("div");
  const dispose = mountView(host, () => <TerminalView sessionId={id()} />);
  await interact(() => select("second"));
  await vi.waitFor(() => {
    flush();
    expect(terminal.write).toHaveBeenCalledWith("next", expect.any(Function));
  });
  await interact(() => first.resolve("old"));
  expect(terminal.write).not.toHaveBeenCalledWith("old", expect.any(Function));
  expect(read).toHaveBeenCalledTimes(2);
  dispose();
  expect(terminal.dispose).toHaveBeenCalledOnce();
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => { resolve = done; });
  return { promise, resolve };
}
