import { render, type JSX } from "@solidjs/web";
import { vi } from "vitest";
import { flush } from "solid-js";
import { api } from "../api";
import { ProjectContext } from "./context";
import { createProjectStore } from "./stores";

const roots = new WeakMap<HTMLElement, () => void>();
export function mountView(host: HTMLElement, view: () => JSX.Element) {
  roots.get(host)?.();
  const dispose = render(() => {
    const project = createProjectStore(
      "default",
      (error) => {
        throw error;
      },
      api,
    );
    return <ProjectContext value={project}>{view()}</ProjectContext>;
  }, host);
  flush();
  const cleanup = () => {
    if (roots.get(host) !== cleanup) return;
    roots.delete(host);
    dispose();
  };
  roots.set(host, cleanup);
  return cleanup;
}

export function markup(view: () => JSX.Element) {
  const host = document.createElement("div");
  const dispose = mountView(host, view);
  try {
    return host.innerHTML;
  } finally {
    dispose();
  }
}

export async function interact(operation: () => unknown) {
  await operation();
  flush();
  if (vi.isFakeTimers()) await vi.advanceTimersByTimeAsync(0);
  else await new Promise((resolve) => setTimeout(resolve, 0));
  flush();
}
