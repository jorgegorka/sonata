// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { BuiltinPackOutcome, BuiltinPackPreview } from "../api";
import i18n from "../i18n";
import BuiltinPackInstaller from "./BuiltinPackInstaller";

const mocks = vi.hoisted(() => ({ preview: vi.fn(), install: vi.fn(), imported: vi.fn(), run: vi.fn() }));
vi.mock("../api", () => ({ api: { previewBuiltinPack: mocks.preview, installBuiltinPack: mocks.install } }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
let root: Root;
let host: HTMLElement;
const providers = { "dev-writer": { provider: "codex", model: null }, "dev-reviewer": { provider: "claude", model: null } };
const initial: BuiltinPackPreview = {
  preview: {
    token: "fresh", can_add_new: true, can_replace: true,
    providers: [{ handle: "dev-writer", provider: "codex", model: null }, { handle: "dev-reviewer", provider: "claude", model: null }],
    bots: [{ name: "dev-writer", target: "dev-writer", status: { kind: "new" } }],
    skills: [{ name: "dev-delivery", target: "dev-delivery", status: { kind: "new" } }],
    workflows: [{ name: "Dev: Deliver batch", target: "Dev: Deliver batch", status: { kind: "new" } }],
  }, changes: [], workflow_id: null,
};
const done: BuiltinPackOutcome = { outcome: "done", preview: { ...initial, workflow_id: "batch-id" }, report: { written: [{ kind: "workflow", name: "Dev: Deliver batch", replaced: false }], error: null, backup: null } };
function Panel() {
  const [busy, setBusy] = useState(false);
  return <BuiltinPackInstaller disabled={busy} onBusy={setBusy} onImported={mocks.imported} onRun={mocks.run} />;
}
const button = (text: string) => {
  const found = [...host.querySelectorAll("button")].find(b => b.textContent === text);
  expect(found, text).toBeDefined();
  return found!;
};
const click = (text: string) => act(async () => button(text).click());
const open = () => click("Install Development Delivery");
beforeEach(async () => {
  for (const mock of Object.values(mocks)) mock.mockReset();
  mocks.preview.mockResolvedValue(initial);
  mocks.install.mockResolvedValue(done);
  await i18n.changeLanguage("en");
  host = document.createElement("div"); document.body.append(host); root = createRoot(host);
  await act(async () => root.render(<Panel />));
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it("opens the embedded preview with suggested providers and installs only on confirmation", async () => {
  expect(mocks.preview).not.toHaveBeenCalled();
  await open();
  expect(mocks.preview).toHaveBeenCalledWith("development-delivery", {});
  expect([...host.querySelectorAll("select")].map(s => s.value)).toEqual(["codex", "claude"]);
  expect(mocks.install).not.toHaveBeenCalled();
  await click("Install");
  expect(mocks.install).toHaveBeenCalledExactlyOnceWith("development-delivery", "add_new", "fresh", providers);
  expect(mocks.run).not.toHaveBeenCalled();
  expect(mocks.imported).toHaveBeenCalledOnce();
  await click("Start a development task");
  expect(mocks.run).toHaveBeenCalledWith("batch-id");
});

it("cancels without changes and recognizes an existing complete installation", async () => {
  await open();
  await click("Cancel");
  expect(mocks.install).not.toHaveBeenCalled();
  mocks.preview.mockResolvedValue({ ...initial, workflow_id: "existing-batch" });
  await open();
  expect(host.textContent).toContain("already installed");
  await click("Start a development task");
  expect(mocks.run).toHaveBeenCalledWith("existing-batch");
  expect(mocks.install).not.toHaveBeenCalled();
});

it("waits for provider previews and suppresses repeated install clicks", async () => {
  await open();
  let resolve!: (p: BuiltinPackPreview) => void;
  mocks.preview.mockReturnValue(new Promise<BuiltinPackPreview>(r => { resolve = r; }));
  const select = host.querySelector("select")!;
  await act(async () => { select.value = "opencode"; select.dispatchEvent(new Event("change", { bubbles: true })); });
  expect(button("Install").disabled).toBe(true);
  const updated: BuiltinPackPreview = { ...initial, preview: { ...initial.preview, token: "opencode", providers: [{ handle: "dev-writer", provider: "opencode", model: null }, initial.preview.providers![1]] } };
  await act(async () => resolve(updated));
  let finish!: (r: BuiltinPackOutcome) => void;
  mocks.install.mockReturnValue(new Promise<BuiltinPackOutcome>(r => { finish = r; }));
  await act(async () => { const install = button("Install"); install.click(); install.click(); });
  expect(mocks.install).toHaveBeenCalledExactlyOnceWith("development-delivery", "add_new", "opencode", { ...providers, "dev-writer": { provider: "opencode", model: null } });
  await act(async () => finish(done));
});

it("requires a fresh replacement decision when content or shared-skill usage changed", async () => {
  await open();
  const replacement: BuiltinPackPreview = { ...initial, preview: { ...initial.preview, token: "changed", can_add_new: false }, changes: [{ kind: "skill", name: "dev-delivery", changed_fields: [], changed_files: ["scripts/coordinator.py"], affected_projects: ["Other project"] }] };
  mocks.install.mockResolvedValueOnce({ outcome: "changed", preview: replacement });
  await click("Install");
  expect(host.textContent).toContain("Your setup changed");
  expect(host.textContent).toContain("Other project");
  expect(host.textContent).toContain("scripts/coordinator.py");
  expect(mocks.install).toHaveBeenCalledOnce();
  await click("Replace listed components");
  expect(mocks.install).toHaveBeenLastCalledWith("development-delivery", "add_and_replace", "changed", providers);
});

it("requires a refreshed preview after an uncertain error and retains provider selections", async () => {
  await open();
  mocks.install.mockRejectedValueOnce({ code: "internal", params: { error: "Connection lost" } });
  await click("Install");
  expect(button("Install").disabled).toBe(true);
  expect(host.textContent).toContain("Connection lost");
  await click("Refresh preview");
  expect(mocks.preview).toHaveBeenLastCalledWith("development-delivery", providers);
  expect(button("Install").disabled).toBe(false);
});

it("reports partial writes and offers recovery without claiming installation succeeded", async () => {
  await open();
  mocks.install.mockResolvedValueOnce({ outcome: "done", preview: initial, report: { written: [{ kind: "bot", name: "dev-writer", replaced: false }], backup: null, error: { code: "internal", params: { error: "Disk full" } } } });
  await click("Install");
  expect(host.textContent).toContain("dev-writer");
  expect(host.textContent).toContain("Disk full");
  expect(host.textContent).not.toContain("Start a development task");
  expect(mocks.imported).toHaveBeenCalledOnce();
  await click("Refresh preview");
  expect(button("Install").disabled).toBe(false);
});

it("ignores completion from a previous project after the view unmounts", async () => {
  await open();
  let finish!: (r: BuiltinPackOutcome) => void;
  mocks.install.mockReturnValue(new Promise<BuiltinPackOutcome>(r => { finish = r; }));
  await click("Install");
  await act(async () => root.render(<Panel key="another-project" />));
  await act(async () => finish(done));
  expect(mocks.imported).not.toHaveBeenCalled();
  expect(host.textContent).not.toContain("is installed");
  expect(button("Install Development Delivery").disabled).toBe(false);
});
