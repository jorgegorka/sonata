import { render, type JSX } from "@solidjs/web";
import { flush } from "solid-js";
import { api } from "../api";
import { ProjectContext } from "./context";
import { createProjectStore } from "./stores";

export function mountView(host: HTMLElement, view: () => JSX.Element) {
  const dispose = render(() => {
    const project = createProjectStore("default", error => { throw error; }, api);
    return <ProjectContext value={project}>{view()}</ProjectContext>;
  }, host);
  flush();
  return dispose;
}

export function markup(view: () => JSX.Element) {
  const host = document.createElement("div");
  const dispose = mountView(host, view);
  try { return host.innerHTML; }
  finally { dispose(); }
}

export async function interact(operation: () => unknown) {
  await operation();
  flush();
  await new Promise(resolve => setTimeout(resolve, 0));
  flush();
}
