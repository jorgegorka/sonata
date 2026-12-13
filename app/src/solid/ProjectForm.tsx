import { createUniqueId, createSignal, onCleanup, untrack } from "solid-js";
import { t } from "./i18n";
import { open } from "@tauri-apps/plugin-dialog";
import { api, type Project, type ProjectInput, type Provider } from "../api";
import { PROVIDERS } from "../botForm";
import { errorMessage } from "../errors";
import { Button, Dialog, DialogHeader, Field, Icon } from "./ui";
import { createFormGuard } from "./actions";

export default function ProjectForm(props: {
  project?: Project;
  onSaved: (project: Project) => void;
  onClose: () => void;
}) {
  const id = createUniqueId();
  const [draft, setDraft] = createSignal<ProjectInput>(() => ({
    name: props.project?.name ?? "",
    default_directory: props.project?.default_directory ?? null,
    default_provider: props.project?.default_provider ?? "claude",
  }));
  const initial = untrack(draft);
  const guard = createFormGuard(() => JSON.stringify(initial) !== JSON.stringify(draft()), props.onClose);
  let mounted = true;
  let picking = false;
  const [pickerBusy, setPickerBusy] = createSignal(false);
  const [pickerError, setPickerError] = createSignal<string | null>(null);
  onCleanup(() => {
    mounted = false;
  });
  const locked = () => guard.locked() || pickerBusy();
  const close = () => {
    if (!picking) void guard.requestClose();
  };
  async function choose() {
    if (locked() || picking) return;
    picking = true;
    setPickerBusy(true);
    setPickerError(null);
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        defaultPath: draft().default_directory ?? undefined,
      });
      if (mounted && typeof picked === "string") setDraft((current) => ({ ...current, default_directory: picked }));
    } catch (e) {
      if (mounted) setPickerError(errorMessage(t, e));
    } finally {
      picking = false;
      if (mounted) setPickerBusy(false);
    }
  }
  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (locked() || picking || !draft().name.trim() || (!props.project && !draft().default_directory)) return;
    const input = { ...draft(), name: draft().name.trim() };
    void guard.save(
      () => (props.project ? api.updateProject(props.project.id, input) : api.createProject(input)),
      props.onSaved,
    );
  }
  return (
    <Dialog labelledBy={`${id}-heading`} onRequestClose={close} submitOnShortcut>
      <form class="dialog-form" onSubmit={submit} aria-busy={guard.busy() ? "true" : "false"}>
        <DialogHeader
          id={`${id}-heading`}
          title={t(props.project ? "projects.edit" : "projects.add")}
          icon="folder"
          locked={locked()}
          onClose={close}
        />
        <div class="dialog-body form-stack">
          <Field label={t("projects.name")} class="title-field">
            <input
              class="editor-title"
              data-autofocus
              required
              placeholder={t("projects.name")}
              disabled={locked()}
              value={draft().name}
              onInput={(e) => setDraft({ ...draft(), name: e.currentTarget.value })}
            />
          </Field>
          <div class="form-field">
            <span id={`${id}-directory`} class="field-label">
              {t("projects.directory")}
            </span>
            <div class="directory-control">
              <span class="path">{draft().default_directory ?? t("setup.projectNone")}</span>
              <Button disabled={locked()} aria-describedby={`${id}-directory`} onClick={() => void choose()}>
                <Icon name="folder" />
                {t("setup.chooseCheckout")}
              </Button>
            </div>
          </div>
          <Field label={t("projects.provider")} hint={t("projects.defaultsHint")}>
            <select
              value={draft().default_provider}
              disabled={locked()}
              onChange={(e) => setDraft({ ...draft(), default_provider: e.currentTarget.value as Provider })}
            >
              {PROVIDERS.map((provider) => (
                <option value={provider}>{t(`providers.${provider}`)}</option>
              ))}
            </select>
          </Field>
          {(guard.error() || pickerError()) && (
            <div class="error" role="alert">
              {guard.error() || pickerError()}
            </div>
          )}
        </div>
        <footer class="dialog-footer actions">
          <Button disabled={locked()} onClick={close}>
            {t("createBot.cancel")}
          </Button>
          <Button
            type="submit"
            variant="primary"
            disabled={locked() || !draft().name.trim() || (!props.project && !draft().default_directory)}
          >
            {t(guard.busy() ? "botForm.saving" : "botForm.save")}
          </Button>
        </footer>
      </form>
    </Dialog>
  );
}
