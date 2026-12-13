import { createSignal } from "solid-js";
import { language, t } from "./i18n";
import { PageHeader } from "./ui";
import { useProjectApi } from "./context";

import { ask } from "@tauri-apps/plugin-dialog";
import { type BotView, type SessionView, type Task } from "../api";
import { lastRunText, nextRunText, scheduleText, skipText, sortTasks } from "../tasks";

interface Props {
  tasks: Task[];
  bots: BotView[];
  sessions: SessionView[];
  onNew: () => void;
  onEdit: (taskId: string) => void;
  onOpenSession: (sessionId: string) => void;
  onError: (error: unknown) => void;
}

export default function TasksView(props: Props) {
  const api = useProjectApi();

  const [running, setRunning] = createSignal<string[]>([]);

  async function runNow(task: Task) {
    setRunning((ids) => [...ids, task.id]);
    try {
      await api.runTaskNow(task.id);
    } catch (e) {
      props.onError(e);
    } finally {
      setRunning((ids) => ids.filter((id) => id !== task.id));
    }
  }

  async function remove(task: Task) {
    const confirmed = await ask(t("tasks.deleteConfirm", { name: task.name }), {
      title: t("tasks.deleteTitle"),
      kind: "warning",
      okLabel: t("tasks.delete"),
      cancelLabel: t("taskForm.cancel"),
    });
    if (!confirmed) return;
    try {
      await api.deleteTask(task.id);
    } catch (e) {
      props.onError(e);
    }
  }

  return (
    <div class="page resource-page">
      <PageHeader
        title={t("tasks.title")}
        description={t("tasks.intro")}
        actions={
          <>
            <button class="primary" onClick={props.onNew}>
              {t("tasks.new")}
            </button>
          </>
        }
      />
      {props.tasks.length === 0 && <p class="empty-state">{t("tasks.empty")}</p>}
      <ul class="resource-list">
        {sortTasks(props.tasks).map((task) => {
          const bot = props.bots.find((b) => b.id === task.bot_id);
          const last = lastRunText(t, task, props.sessions, language());
          const skip = skipText(t, task, language());
          return (
            <li class={task.enabled ? "task-row" : "task-row off"}>
              <div class="resource-heading">
                <strong>{task.name}</strong>
                {bot && (
                  <span class="task-bot">
                    <span class="status-dot" style={{ background: bot.color }} />
                    <span class="muted">@{bot.handle}</span>
                  </span>
                )}
                <label class="task-switch">
                  <input
                    type="checkbox"
                    checked={task.enabled}
                    aria-label={t("tasks.switch", { name: task.name })}
                    onChange={(e) => void api.setTaskEnabled(task.id, e.currentTarget.checked).catch(props.onError)}
                  />

                  <span>{t(task.enabled ? "tasks.on" : "tasks.off")}</span>
                </label>
              </div>
              <span class="muted">{scheduleText(t, task, language())}</span>
              <span class="muted">{t("tasks.next", { when: nextRunText(t, task, language()) })}</span>
              <span class="muted">
                {t("tasks.last")}{" "}
                {last.sessionId ? (
                  <button class="link-button" onClick={() => props.onOpenSession(last.sessionId!)}>
                    {last.text}
                  </button>
                ) : (
                  last.text
                )}
              </span>
              {skip && <span class="task-skip">{skip}</span>}
              <div class="actions start">
                <button disabled={running().includes(task.id)} onClick={() => void runNow(task)}>
                  {running().includes(task.id) ? t("tasks.running") : t("tasks.runNow")}
                </button>
                <button onClick={() => props.onEdit(task.id)}>{t("tasks.edit")}</button>
                <button class="danger" onClick={() => void remove(task)}>
                  {t("tasks.delete")}
                </button>
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
