// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ImportPreview } from "../api";
import i18n from "../i18n";
import ImportPanel from "./ImportPanel";

const mocks = vi.hoisted(() => ({ preview: vi.fn(), apply: vi.fn() }));
vi.mock("../api", () => ({ api: { previewConfigImport: mocks.preview, importConfig: mocks.apply } }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
let root: Root;
let host: HTMLElement;
const initial: ImportPreview = {
  token: "initial", providers: [{ handle: "dev-writer", provider: "codex", model: null }],
  can_add_new: true, can_replace: true, skills: [], workflows: [],
  bots: [{ name: "dev-writer", target: "dev-writer", status: { kind: "new" } }],
};
function Panel() {
  const [busy, setBusy] = useState(false);
  return <ImportPanel path="/template.yaml" preview={initial} busy={busy} onBusy={setBusy}
    onClose={() => {}} onImported={() => {}} onError={() => {}} />;
}
beforeEach(async () => {
  await i18n.changeLanguage("en");
  mocks.preview.mockReset(); mocks.apply.mockReset();
  host = document.createElement("div"); document.body.append(host); root = createRoot(host);
  await act(async () => root.render(<Panel />));
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it("keeps model typing focused and previews the complete value on blur before importing", async () => {
  let resolve!: (preview: ImportPreview) => void;
  mocks.preview.mockReturnValue(new Promise<ImportPreview>((r) => { resolve = r; }));
  mocks.apply.mockResolvedValue({ outcome: "done", report: { written: [], backup: null, error: null } });
  const input = host.querySelector("input")!;
  input.focus();
  for (const value of ["g", "gp", "gpt-model"]) {
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(input.disabled).toBe(false);
    expect(document.activeElement).toBe(input);
  }
  expect(mocks.preview).not.toHaveBeenCalled();
  await act(async () => input.blur());
  expect(mocks.preview).toHaveBeenCalledExactlyOnceWith("/template.yaml", { "dev-writer": { provider: "codex", model: "gpt-model" } });
  const add = [...host.querySelectorAll("button")].find((b) => b.textContent === "Add new")!;
  expect(add.disabled).toBe(true);
  await act(async () => resolve({ ...initial, token: "selected" }));
  await act(async () => add.click());
  expect(mocks.apply).toHaveBeenCalledWith("/template.yaml", "add_new", "selected", { "dev-writer": { provider: "codex", model: "gpt-model" } });
});

it("offers supported localized providers and the OpenCode model format hint", async () => {
  const select = host.querySelector("select")!;
  expect([...select.options].map((o) => o.value)).toEqual(["", "claude", "codex", "grok", "opencode"]);
  expect(select.options[1].textContent).toBe("Claude Code");
  mocks.preview.mockResolvedValue({ ...initial, token: "opencode", providers: [{ handle: "dev-writer", provider: "opencode", model: null }] });
  await act(async () => { select.value = "opencode"; select.dispatchEvent(new Event("change", { bubbles: true })); });
  expect(host.querySelector("input")!.placeholder).toBe(i18n.t("createBot.modelPlaceholderOpencode"));
});
