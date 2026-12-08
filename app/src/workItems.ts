import type { SessionActivity, WorkItem } from "./api";
import { buildDoneTasks, buildTasks, type BoardInput, type BoardTask } from "./board";

export function taskTitleTooltip(title: string, instructions = ""): string {
  const firstLine = instructions.split(/\r?\n/).map((line) => line.trim()).find(Boolean);
  // Generated titles are excerpts; recover their full line without replacing custom titles.
  return title.endsWith("…") && firstLine?.startsWith(title.slice(0, -1)) && firstLine.length > title.length
    ? firstLine : title;
}

export function taskProgress(parent: string, items: WorkItem[]) {
  const children = items.filter((w) => w.parent_id === parent);
  const finished = children.filter((w) => w.state === "finished" || w.state === "done");
  return { total: children.length, finished: finished.length,
    unsuccessful: finished.filter((w) => ["failed", "blocked", "cancelled"].includes(w.outcome ?? "")).length };
}

export function taskExecution(item: WorkItem, input: BoardInput): BoardTask | null {
  const members = input.sessions.filter((s) => item.session_ids.includes(s.id));
  const root = members.find((s) => s.id === item.primary_session_id);
  if (!root) return null;
  const sessions = members.map((s) => ({ ...s, title: s.id === root.id ? item.title : s.title,
    archived_at: item.archived_at, opened_by: s.id === root.id ? null : root.id }));
  // Cancelling cuts off its bots' turns, and the engine sends no turn of a cancelled task again: none waits for the user.
  const activity = item.outcome !== "cancelled" ? input.activity
    : Object.fromEntries(members.flatMap((s): [string, SessionActivity][] =>
      s.id in input.activity ? [[s.id, { ...input.activity[s.id], cut_off: null }]] : []));
  const task = (item.archived_at ? buildDoneTasks({ sessions, activity }) : buildTasks({ ...input, sessions, activity }))[0];
  if (!task) return null;
  // A task's result may come in while one of its bots still works or waits for the user; its card shows that first.
  const column = item.archived_at ? "done"
    : item.state === "needs_you" || task.column === "needs_you" ? "needs_you"
    : item.state === "finished" && task.column === "finished" ? "finished" : "running";
  return { ...task, workItem: item, column, kind: column === "finished" ? "finished" : column === "done" ? "done"
    : task.kind === "finished" ? "working" : task.kind, quietSince: item.archived_at ?? item.finished_at ?? task.quietSince };
}

export function pendingReason(item: WorkItem, items: WorkItem[]): "held" | "dependencies" | "queued" {
  if (item.manual_start) return "held";
  if (item.depends_on.some((id) => items.find((w) => w.id === id)?.execution?.state !== "succeeded")) return "dependencies";
  return "queued";
}
