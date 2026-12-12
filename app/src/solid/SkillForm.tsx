import { createSignal, createEffect } from "solid-js";
import { t } from "./i18n";
import { PageHeader } from "./ui";
import { useProjectApi } from "./context";

import { ask } from "@tauri-apps/plugin-dialog";
import { type Skill, type SkillView } from "../api";
import { deletedAnyway } from "../botForm";
import { errorMessage } from "../errors";
import { canSave, EMPTY_SKILL, type SkillDraft } from "../skills";

interface Props {
  skill?: SkillView;
  onSaved: (skill: Skill) => void;
  onDeleted?: (skillId: string) => void;
  onCancel: () => void;
  onError: (error: unknown) => void;
}

export default function SkillForm(props: Props) {
  const api = useProjectApi();

  const [draft, setDraft] = createSignal<SkillDraft>(
    props.skill ? { name: props.skill.name, description: props.skill.description, body: "" } : EMPTY_SKILL,
  );
  const [loaded, setLoaded] = createSignal(!props.skill);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const set = <K extends keyof SkillDraft>(key: K, value: SkillDraft[K]) => setDraft((d) => ({ ...d, [key]: value }));

  const skillId = props.skill?.id;
  createEffect(
    () => [skillId, props.onError],
    () => {
      if (!skillId) return;
      let cancelled = false;
      api
        .getSkillBody(skillId)
        .then((body) => {
          if (cancelled) return;
          setDraft((d) => ({ ...d, body }));
          setLoaded(true);
        })
        .catch((e) => {
          if (!cancelled) props.onError(e);
        });
      return () => {
        cancelled = true;
      };
    },
  );

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      props.onSaved(props.skill ? await api.updateSkill(props.skill.id, draft()) : await api.createSkill(draft()));
    } catch (err) {
      setError(errorMessage(t, err));
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    if (!props.skill) return;
    const confirmed = await ask(t("skills.deleteConfirm", { name: props.skill.name }), {
      title: t("skills.deleteTitle"),
      kind: "warning",
      okLabel: t("skills.delete"),
      cancelLabel: t("skills.cancel"),
    });
    if (!confirmed) return;
    setBusy(true);
    try {
      await api.deleteSkill(props.skill.id);
      props.onDeleted?.(props.skill.id);
    } catch (err) {
      if (deletedAnyway(err)) {
        props.onDeleted?.(props.skill.id);
        props.onError(err);
        return;
      }
      setError(errorMessage(t, err));
      setBusy(false);
    }
  }

  const inUse = props.skill ? props.skill.used_by.map((h) => `@${h}`).join(", ") : "";
  return (
    <form class="editor-page" onSubmit={submit}>
      <PageHeader title={props.skill ? t("skills.editTitle", { name: props.skill.name }) : t("skills.createTitle")} />
      <p class="muted">{props.skill ? t("skills.folder", { slug: props.skill.slug }) : t("skills.folderHint")}</p>
      <label>
        {t("skills.name")}
        <input
          class="editor-title"
          value={draft().name}
          onInput={(e) => set("name", e.currentTarget.value)}
          placeholder={t("skills.namePlaceholder")}
          maxlength={64}
          required
          autofocus
        />
      </label>
      <label>
        {t("skills.description")}
        <textarea
          value={draft().description}
          onInput={(e) => set("description", e.currentTarget.value)}
          rows={2}
          maxlength={1024}
          required
        />

        <span class="muted">{t("skills.descriptionHint")}</span>
      </label>
      <label>
        {t("skills.body")}
        <textarea
          value={draft().body}
          onInput={(e) => set("body", e.currentTarget.value)}
          placeholder={loaded() ? t("skills.bodyPlaceholder") : t("skills.loading")}
          disabled={!loaded()}
          rows={14}
        />
      </label>
      {props.skill && props.skill.used_by.length > 0 && <p class="muted">{t("skills.appliesNext")}</p>}
      {error() && (
        <div class="error" role="alert">
          {error()}
        </div>
      )}

      {props.skill && (
        <section class="danger-zone">
          <h2>{t("skills.deleteTitle")}</h2>
          <p class="muted">{inUse ? t("skills.inUse", { bots: inUse }) : t("skills.deleteHint")}</p>
          <div>
            <button type="button" class="danger" disabled={busy() || inUse !== ""} onClick={() => void remove()}>
              {t("skills.delete")}
            </button>
          </div>
        </section>
      )}
      <footer class="editor-footer actions">
        <button type="button" onClick={props.onCancel}>
          {t("skills.cancel")}
        </button>
        <button type="submit" class="primary" disabled={busy() || !loaded() || !canSave(draft())}>
          {busy()
            ? t(props.skill ? "skills.saving" : "skills.creating")
            : t(props.skill ? "skills.save" : "skills.create")}
        </button>
      </footer>
    </form>
  );
}
