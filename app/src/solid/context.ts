import { createContext, useContext } from "solid-js";
import type { ProjectStore } from "./stores";

export const ProjectContext = createContext<ProjectStore>();
export const OpenLinkContext = createContext<((url: string) => void) | null>(null);
export function useProject() {
  const project = useContext(ProjectContext);
  if (!project) throw Error("Missing project context");
  return project;
}
export function useProjectApi() {
  return useProject().api;
}
