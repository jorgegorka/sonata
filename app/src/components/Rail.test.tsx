// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../i18n";
import Rail from "./Rail";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const nothing = () => {};
let host: HTMLElement, root: Root;

beforeEach(async () => {
  await i18n.changeLanguage("en");
  host = document.createElement("div"); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

async function rail(open: "board" | "bots" | "workflows" | null = null, onBots = nothing, onWorkflows = nothing) {
  await act(async () => root.render(<Rail
    overviewOpen={false} onOverview={nothing}
    boardOpen={open === "board"} botsOpen={open === "bots"} workflowsOpen={open === "workflows"}
    tasksOpen={false} archiveOpen={false} settingsOpen={false}
    onBoard={nothing} onBots={onBots} onWorkflows={onWorkflows}
    onTasks={nothing} onArchive={nothing} onSettings={nothing}
  />));
}

describe("the rail", () => {
  it("puts one Bots entry directly below Tasks, keeping the other destinations", async () => {
    await rail();
    expect([...host.querySelectorAll("button")].map((button) => button.getAttribute("aria-label")))
      .toEqual(["Overview", "Tasks", "Bots", "Workflows", "Recurring tasks", "Archive", "Settings"]);
  });

  it.each([["board", "Tasks"], ["bots", "Bots"], ["workflows", "Workflows"]] as const)(
    "selects the %s destination", async (open, label) => {
      await rail(open);
      expect([...host.querySelectorAll(".selected")].map((button) => button.getAttribute("aria-label"))).toEqual([label]);
      await rail();
      expect(host.querySelector(".selected")).toBeNull();
    },
  );

  it("opens the Bots page and keeps Workflows reachable", async () => {
    const onBots = vi.fn(), onWorkflows = vi.fn();
    await rail("bots", onBots, onWorkflows);
    const bots = host.querySelector<HTMLButtonElement>('button[aria-label="Bots"]')!;
    expect(bots.title).toBe("Bots");
    expect(bots.getAttribute("aria-current")).toBe("page");
    await act(async () => bots.click());
    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Workflows"]')!.click());
    expect(onBots).toHaveBeenCalledOnce();
    expect(onWorkflows).toHaveBeenCalledOnce();
  });
});
