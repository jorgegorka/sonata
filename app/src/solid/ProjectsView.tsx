import { createSignal, Show } from "solid-js";
import { t } from "./i18n";
import { ask } from "@tauri-apps/plugin-dialog";
import { api, type Project } from "../api";
import ProjectForm from "./ProjectForm";
import { Button, PageHeader, Icon, StatusBadge } from "./ui";

interface Props {
  projects: Project[];
  adding: boolean;
  onChanged: (selected?: string) => void;
  onClose: () => void;
  onError: (e: unknown) => void;
  /** Opens the project's Delivery setup. */
  onDeliverySetup: (project: Project) => void;
}
export default function ProjectsView(props: Props) {
  const [editing, setEditing] = createSignal<Project | "new" | null>(() => (props.adding ? "new" : null));
  const [busy, setBusy] = createSignal(false);
  async function archive(project: Project) {
    setBusy(true);
    try {
      if (
        !(await ask(t("projects.archiveConfirm", { name: project.name }), {
          title: t("projects.archive"),
          kind: "warning",
        }))
      )
        return;
      await api.archiveProject(project.id);
      props.onChanged();
    } catch (e) {
      props.onError(e);
    } finally {
      setBusy(false);
    }
  }
  async function restore(project: Project) {
    setBusy(true);
    try {
      await api.restoreProject(project.id);
      props.onChanged(project.id);
    } catch (e) {
      props.onError(e);
    } finally {
      setBusy(false);
    }
  }
  return (
    <section class="page projects-view">
      <PageHeader
        title={t("projects.manage")}
        actions={
          <>
            <Button variant="ghost" onClick={props.onClose}>
              {t("projects.back")}
            </Button>
            <Button variant="primary" onClick={() => setEditing("new")}>
              <Icon name="plus" />
              {t("projects.add")}
            </Button>
          </>
        }
      />
      <Show when={editing()} keyed>
        {(item) => (
          <ProjectForm
            project={item === "new" ? undefined : item}
            onClose={() => setEditing(null)}
            onSaved={(saved) => {
              setEditing(null);
              props.onChanged(saved.id);
            }}
          />
        )}
      </Show>
      <ul class="project-list">
        {props.projects.map((p) => (
          <li>
            <div>
              <strong>{p.name}</strong>
              {p.archived_at && <StatusBadge>{t("projects.archived")}</StatusBadge>}
              <p class="path">{p.default_directory ?? t("setup.projectNone")}</p>
              <span class="muted">{t(`providers.${p.default_provider}`)}</span>
            </div>
            <div class="actions">
              {p.archived_at ? (
                <button disabled={busy()} onClick={() => void restore(p)}>
                  {t("projects.restore")}
                </button>
              ) : (
                <>
                  <button disabled={busy()} onClick={() => setEditing(p)}>
                    {t("projects.edit")}
                  </button>
                  <button disabled={busy()} onClick={() => props.onDeliverySetup(p)}>
                    {t("projects.deliverySetup")}
                  </button>
                  <button disabled={busy()} onClick={() => void archive(p)}>
                    {t("projects.archive")}
                  </button>
                </>
              )}
            </div>
          </li>
        ))}
      </ul>
      <p class="muted">{t("projects.archiveHint")}</p>
    </section>
  );
}
