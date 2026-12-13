import { interact, mountView } from "./testing";
// @vitest-environment happy-dom
import { beforeAll, beforeEach, afterEach, expect, it, vi } from "vitest";
import i18n from "./i18n";
import SettingsView from "./SettingsView";

const api = vi.hoisted(() => ({ getSettings: vi.fn(), setAutomaticUpdates: vi.fn() }));
vi.mock("../api", () => ({ api }));
vi.mock("./HerdrCheck", () => ({ default: () => null }));
vi.mock("./ProviderChecks", () => ({ default: () => null }));
vi.mock("./ImportPanel", () => ({ default: () => null }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
let dispose: () => void, host: HTMLElement;
const error = vi.fn();
const checkbox = () => host.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
const render = () =>
  interact(
    async () =>
      (dispose = mountView(host, () => (
        <SettingsView providers={[]} onCheckProviders={vi.fn()} onBotsChanged={vi.fn()} onError={error} />
      ))),
  );
beforeAll(() => i18n.changeLanguage("en"));
beforeEach(() => {
  api.getSettings.mockResolvedValue({ automatic_updates: true, hop_limit: 12, language: "en", language_system: "en" });
  api.setAutomaticUpdates.mockReset().mockResolvedValue(undefined);
  error.mockReset();
  host = document.createElement("div");
  document.body.appendChild(host);
});
afterEach(async () => {
  await interact(async () => dispose());
  host.remove();
});

it("shows the persisted checkbox and saves immediately", async () => {
  await render();
  expect(checkbox().checked).toBe(true);
  expect(checkbox().closest("label")?.textContent).toContain("Automatic updates");
  await interact(async () => checkbox().click());
  expect(api.setAutomaticUpdates).toHaveBeenCalledWith(false);
  expect(checkbox().checked).toBe(false);
});

it("retains the persisted value and reports a save failure", async () => {
  api.setAutomaticUpdates.mockRejectedValue(new Error("disk unavailable"));
  await render();
  await interact(async () => checkbox().click());
  expect(checkbox().checked).toBe(true);
  expect(error).toHaveBeenCalledOnce();
  expect(checkbox().disabled).toBe(false);
});

it("disables the checkbox while saving", async () => {
  let finish!: () => void;
  api.setAutomaticUpdates.mockReturnValue(
    new Promise<void>((resolve) => {
      finish = resolve;
    }),
  );
  await render();
  await interact(async () => checkbox().click());
  expect(checkbox().disabled).toBe(true);
  expect(checkbox().checked).toBe(false);
  await interact(async () => finish());
  expect(checkbox().checked).toBe(false);
});
