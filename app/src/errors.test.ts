import i18next, { type TFunction } from "i18next";
import { describe, expect, it } from "vitest";
import en from "../locales/en.json";
import es from "../locales/es.json";
import { errorMessage, failUnless, isCommandError, systemParams } from "./errors";

function english() {
  return i18next.createInstance().init({ lng: "en", resources: { en: { translation: en } }, interpolation: { escapeValue: false } });
}

describe("errorMessage", () => {
  it("translates a command error with its values", async () => {
    const t = await english();
    expect(errorMessage(t, { code: "fileTooLarge", params: { path: "/a/b.pdf", mb: "120" } })).toBe(
      "/a/b.pdf is 120 MB. The limit is 100 MB per file.",
    );
  });

  it("names the Delivery role a refusal is about as Delivery setup labels it", async () => {
    const t = await english();
    const missing = (role: string) => errorMessage(t, { code: "deliveryRoleMissing", params: { role } });
    expect(missing("writer")).toBe("The bot chosen for “Writes the code” is no longer in this project. Choose another in Delivery setup.");
    expect(missing("reviewer")).toBe("The bot chosen for “Reviews the code” is no longer in this project. Choose another in Delivery setup.");
    expect(missing("qa")).toBe("The bot chosen for “Tests the result” is no longer in this project. Choose another in Delivery setup.");
    expect(missing("boss")).toBe("The bot chosen for “boss” is no longer in this project. Choose another in Delivery setup.");
  });

  it("names the Delivery role in the user's language", async () => {
    const t = await i18next.createInstance().init({
      lng: "es", resources: { es: { translation: es } }, interpolation: { escapeValue: false },
    });
    expect(errorMessage(t, { code: "deliveryRoleMissing", params: { role: "qa" } })).toBe(
      "El bot elegido para «Prueba el resultado» ya no está en este proyecto. Elige otro en la configuración de entrega.",
    );
  });

  it("names the model an effort refusal is about, when the levels are that model's own", async () => {
    const t = await english();
    const levels = { effort: "ultra", levels: "low, medium, high, xhigh, max" };
    expect(errorMessage(t, { code: "effortUnknown", params: { provider: "codex", model: "gpt-6-luna", context: "model", ...levels } }))
      .toBe("gpt-6-luna has no effort level ultra. Choose one of low, medium, high, xhigh, max, or Default.");
    expect(errorMessage(t, { code: "effortUnknown", params: { provider: "codex", ...levels } }))
      .toBe("codex has no effort level ultra. Choose one of low, medium, high, xhigh, max, or Default.");
    expect(errorMessage(t, { code: "effortNotOffered", params: { provider: "grok", model: "grok-code", context: "model" } }))
      .toBe("grok-code has no effort setting. Leave it at Default.");
    expect(errorMessage(t, { code: "effortNotOffered", params: { provider: "opencode" } }))
      .toBe("opencode has no effort setting. Leave it at Default.");
  });

  it("shows an unknown code inside the generic text", async () => {
    const t = await english();
    expect(errorMessage(t, { code: "nope", params: {} })).toBe("Something went wrong: nope");
  });

  it("shows anything else as text inside the generic text", async () => {
    const t = await english();
    expect(errorMessage(t, new Error("boom"))).toBe("Something went wrong: Error: boom");
    expect(isCommandError("boom")).toBe(false);
    expect(isCommandError({ code: "botNotFound", params: {} })).toBe(true);
  });

  it("translates a refusal code inside a system notice", () => {
    const t = ((key: string, opts?: { error?: string }) =>
      key === "errors.botStarting" ? "Starting!" : `${key}:${opts?.error ?? ""}`) as unknown as TFunction;
    expect(systemParams(t, { code: "botStarting", error: "raw" })).toEqual({ code: "botStarting", error: "Starting!" });
    expect(systemParams(t, { error: "raw" })).toEqual({ error: "raw" });
    expect(systemParams(t, null)).toEqual({});
  });
});

describe("failUnless", () => {
  it("passes on every error but the one with the code it expects", () => {
    const failed: unknown[] = [];
    const fail = failUnless("sessionNotFound", (e) => failed.push(e));
    fail({ code: "sessionNotFound", params: { id: "s1" } });
    fail({ code: "botNotFound" });
    fail(new Error("boom"));
    expect(failed).toEqual([{ code: "botNotFound" }, new Error("boom")]);
  });
});
