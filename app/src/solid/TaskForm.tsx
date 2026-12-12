import { createUniqueId, createSignal } from "solid-js";
import { t } from "./i18n";
import { useProjectApi } from "./context";

import { type BotView, type Task } from "../api";
import { defaultStart, formErrors, type TaskFormInput } from "../tasks";
import { Button, Dialog, DialogHeader, Field } from "./ui";
import { createFormGuard } from "./actions";

interface Props {
  task?: Task;
  bots: BotView[];
  onSaved: (task: Task) => void;
  onCancel: () => void;
}

export default function TaskForm(props: Props) {
  const api = useProjectApi();

  const id = createUniqueId();
  const [draft, setDraft] = createSignal<TaskFormInput>(() => {
    const at = props.task?.at ?? "09:00";
    return {
      name: props.task?.name ?? "",
      bot_id: props.task?.bot_id ?? props.bots[0]?.id ?? "",
      prompt: props.task?.prompt ?? "",
      every_days: props.task?.every_days ?? 7,
      at,
      starts_on: defaultStart(props.task ?? null, new Date(), at),
    };
  });
  const initial = draft();
  const guard = createFormGuard(() => JSON.stringify(initial) !== JSON.stringify(draft()), props.onCancel);
  const [startPicked, setStartPicked] = createSignal(false);
  const [shown, setShown] = createSignal(false);
  const set = <K extends keyof TaskFormInput>(key: K, value: TaskFormInput[K]) =>
    setDraft((d) => ({ ...d, [key]: value }));
  const setAt = (at: string) =>
    setDraft((d) => ({
      ...d,
      at,
      starts_on:
        !props.task && !startPicked() && !formErrors({ ...d, at }).at
          ? defaultStart(null, new Date(), at)
          : d.starts_on,
    }));
  const errors = () => formErrors(draft());
  const problem = (field: keyof TaskFormInput) =>
    shown() && errors()[field] ? (
      <span class="error-text" role="alert">
        {t(errors()[field]!)}
      </span>
    ) : null;
  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (guard.locked()) return;
    setShown(true);
    if (Object.keys(errors()).length) return;
    const input = { ...draft(), name: draft().name.trim() };
    void guard.save(() => (props.task ? api.updateTask(props.task.id, input) : api.createTask(input)), props.onSaved);
  }
  return (
    <Dialog labelledBy={`${id}-heading`} onRequestClose={() => void guard.requestClose()} submitOnShortcut>
      <form class="dialog-form" onSubmit={submit} novalidate aria-busy={guard.busy() ? "true" : "false"}>
        <DialogHeader
          id={`${id}-heading`}
          icon="schedule"
          title={props.task ? t("taskForm.editTitle", { name: props.task.name }) : t("taskForm.createTitle")}
          locked={guard.locked()}
          onClose={() => void guard.requestClose()}
        />
        <div class="dialog-body form-stack">
          <Field label={t("taskForm.name")} class="title-field" error={problem("name")}>
            <input
              class="editor-title"
              data-autofocus
              value={draft().name}
              disabled={guard.locked()}
              onInput={(e) => set("name", e.currentTarget.value)}
              placeholder={t("taskForm.namePlaceholder")}
              aria-invalid={shown() && !!errors().name ? "true" : "false"}
            />
          </Field>
          <Field label={t("taskForm.prompt")} hint={t("taskForm.promptHint")} error={problem("prompt")}>
            <textarea
              class="editor-description"
              value={draft().prompt}
              disabled={guard.locked()}
              onInput={(e) => set("prompt", e.currentTarget.value)}
              rows={5}
              aria-invalid={shown() && !!errors().prompt ? "true" : "false"}
            />
          </Field>
          <Field label={t("taskForm.bot")} error={problem("bot_id")}>
            <select
              value={draft().bot_id}
              disabled={guard.locked()}
              onChange={(e) => set("bot_id", e.currentTarget.value)}
              aria-invalid={shown() && !!errors().bot_id ? "true" : "false"}
            >
              {props.bots.length === 0 && <option value="">{t("taskForm.noBots")}</option>}
              {props.bots.map((bot) => (
                <option value={bot.id}>
                  {bot.display_name} (@{bot.handle})
                </option>
              ))}
            </select>
          </Field>
          <div class="task-when">
            <Field label={t("taskForm.every")} hint={t("taskForm.days")} error={problem("every_days")}>
              <input
                type="number"
                min={1}
                max={365}
                value={Number.isNaN(draft().every_days) ? "" : draft().every_days}
                disabled={guard.locked()}
                onInput={(e) =>
                  set("every_days", e.currentTarget.value === "" ? Number.NaN : Number(e.currentTarget.value))
                }
                aria-invalid={shown() && !!errors().every_days ? "true" : "false"}
              />
            </Field>
            <Field label={t("taskForm.at")} error={problem("at")}>
              <input
                type="time"
                value={draft().at}
                disabled={guard.locked()}
                onInput={(e) => setAt(e.currentTarget.value)}
                aria-invalid={shown() && !!errors().at ? "true" : "false"}
              />
            </Field>
            <Field label={t("taskForm.startingOn")} error={problem("starts_on")}>
              <input
                type="date"
                value={draft().starts_on}
                disabled={guard.locked()}
                onInput={(e) => {
                  setStartPicked(true);
                  set("starts_on", e.currentTarget.value);
                }}
                aria-invalid={shown() && !!errors().starts_on ? "true" : "false"}
              />
            </Field>
          </div>
          {guard.error() && (
            <div class="error" role="alert">
              {guard.error()}
            </div>
          )}
        </div>
        <footer class="dialog-footer actions">
          <Button onClick={() => void guard.requestClose()} disabled={guard.locked()}>
            {t("taskForm.cancel")}
          </Button>
          <Button type="submit" variant="primary" disabled={guard.locked() || props.bots.length === 0}>
            {guard.busy()
              ? t(props.task ? "taskForm.saving" : "taskForm.creating")
              : t(props.task ? "taskForm.save" : "taskForm.create")}
          </Button>
        </footer>
      </form>
    </Dialog>
  );
}
