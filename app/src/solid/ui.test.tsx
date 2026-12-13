import { render, type JSX } from "@solidjs/web";
import { createRoot, flush } from "solid-js";
import { afterEach, expect, test, vi } from "vitest";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ask } from "@tauri-apps/plugin-dialog";
import { Markdown } from "./Markdown";
import { OpenLinkContext } from "./context";
import { Button, Dialog, Icon } from "./ui";
import { createAction, createFormGuard } from "./actions";
import i18n, { t } from "./i18n";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: vi.fn() }));
const cleanups: (() => void)[] = [];
function mount(body: () => JSX.Element) {
  const host = document.createElement("div");
  document.body.append(host);
  const dispose = render(body, host);
  cleanups.push(() => { dispose(); host.remove(); });
  flush();
  return host;
}
afterEach(() => {
  for (const dispose of cleanups.splice(0)) dispose();
  vi.clearAllMocks();
});

test("Markdown keeps untrusted HTML inert and limits images and links", () => {
  const host = mount(() => <Markdown text={'<script>alert(1)</script>\n\n![bad](javascript:bad) [link](javascript:bad)\n\n![ok](https://example.org/a.png)'} />);
  expect(host.querySelector("script,a[href]")).toBeNull();
  expect(host.textContent).toContain("<script>");
  expect(host.querySelectorAll("img")).toHaveLength(1);
  expect(host.querySelector("img")?.alt).toBe("ok");
});

test("card previews unwrap blocks, hub replaces images and parts use plain CommonMark", () => {
  const source = "**bold** ~~deleted~~ [text](https://example.org) ![photo](https://example.org/file)";
  const card = mount(() => <Markdown surface="card" text={source} />);
  expect(card.querySelector("del")?.textContent).toBe("deleted");
  expect(card.querySelector("a,img,p")).toBeNull();
  const hub = mount(() => <Markdown surface="hub" text={source} />);
  expect(hub.querySelector("img")).toBeNull();
  expect(hub.textContent).toContain("photo");
  const parts = mount(() => <Markdown surface="parts" text={source} />);
  expect(parts.querySelector("del")).toBeNull();
  expect(parts.querySelector("strong")?.textContent).toBe("bold");
});

test("links respect external modifiers and GFM tables render", () => {
  const inline = vi.fn();
  const host = mount(() => <OpenLinkContext value={inline}>
    <Markdown text={"| url |\n|---|\n| https://example.org |"} />
  </OpenLinkContext>);
  const link = host.querySelector("table a")!;
  for (const options of [{}, { metaKey: true }, { ctrlKey: true }]) {
    link.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...options }));
  }
  expect(inline).toHaveBeenCalledTimes(1);
  expect(openUrl).toHaveBeenCalledTimes(2);
});

test("translated button updates in place in all four languages", async () => {
  const host = mount(() => <Button variant="primary"><Icon name="plus" />{t("board.newTask")}</Button>);
  const button = host.querySelector("button");
  const labels = new Set();
  for (const lng of ["es", "de", "fr", "en"]) {
    await i18n.changeLanguage(lng);
    flush();
    expect(host.querySelector("button")).toBe(button);
    expect(document.documentElement.lang).toBe(lng);
    labels.add(button?.textContent);
  }
  expect(labels.size).toBe(4);
});

test("dialog handles cancel, keyboard submission and focus return", () => {
  const previous = document.createElement("button");
  document.body.append(previous);
  previous.focus();
  const close = vi.fn();
  const host = mount(() => <Dialog labelledBy="title" onRequestClose={close} submitOnShortcut>
    <h2 id="title">Title</h2><form><input data-autofocus /></form>
  </Dialog>);
  const dialog = host.querySelector("dialog")!;
  const submit = vi.spyOn(host.querySelector("form")!, "requestSubmit").mockImplementation(() => {});
  expect(dialog.open).toBe(true);
  expect(document.activeElement).toBe(host.querySelector("input"));
  dialog.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true }));
  expect(submit).toHaveBeenCalledTimes(1);
  dialog.dispatchEvent(new Event("cancel", { cancelable: true }));
  expect(close).toHaveBeenCalledTimes(1);
  cleanups.pop()!();
  expect(document.activeElement).toBe(previous);
  previous.remove();
});

test("actions exclude duplicate submissions and ignore completions after disposal", async () => {
  const done = vi.fn(), fail = vi.fn(), call = vi.fn(async () => 1);
  const action = createRoot(dispose => { cleanups.push(dispose); return createAction(fail); });
  const result = action.act(call, done);
  void action.act(call, done);
  cleanups.pop()!();
  await result;
  expect(call).toHaveBeenCalledTimes(1);
  expect(done).not.toHaveBeenCalled();
  expect(fail).not.toHaveBeenCalled();
});

test("guard blocks saves during discard confirmation and honors cancellation", async () => {
  const close = vi.fn(), save = vi.fn();
  vi.mocked(ask).mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  const guard = createRoot(dispose => { cleanups.push(dispose); return createFormGuard(() => true, close); });
  const result = guard.requestClose();
  await guard.save(save, vi.fn());
  await result;
  expect(save).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
  await guard.requestClose();
  expect(close).toHaveBeenCalledOnce();
});
