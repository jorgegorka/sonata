import { t } from "./i18n";
import { PageHeader, StatusBadge } from "./ui";
import { useProjectApi } from "./context";

import { open } from "@tauri-apps/plugin-dialog";
import { type Skill, type SkillView } from "../api";
import { usedByKey } from "../skills";

interface Props {
  skills: SkillView[];
  onNew: () => void;
  onOpen: (skillId: string) => void;
  onImported: (skill: Skill) => void;
  onError: (error: unknown) => void;
}

export default function SkillsView(props: Props) {
  const api = useProjectApi();

  async function importFolder() {
    try {
      const picked = await open({ directory: true, multiple: false });
      if (typeof picked !== "string") return;
      props.onImported(await api.importSkill(picked));
    } catch (e) {
      props.onError(e);
    }
  }

  const bots = (handles: string[]) => handles.map((h) => `@${h}`).join(", ");
  return (
    <>
      <PageHeader
        title={t("skills.title")}
        description={t("skills.intro")}
        actions={
          <>
            <button class="primary" onClick={props.onNew}>
              {t("skills.newSkill")}
            </button>
            <button onClick={() => void importFolder()}>{t("skills.import")}</button>
            <button onClick={() => void api.openSkillsFolder().catch(props.onError)}>{t("skills.showFolder")}</button>
          </>
        }
      />
      {props.skills.length === 0 && <p class="empty-state">{t("skills.empty")}</p>}
      <ul class="resource-list">
        {props.skills.map((s) => (
          <li>
            <button class="resource-row" onClick={() => props.onOpen(s.id)}>
              <span class="resource-heading">
                <strong>{s.name}</strong>
                <StatusBadge>{t(`skills.${s.source}`)}</StatusBadge>
              </span>
              <span class="muted">{s.description}</span>
              <span class="muted">{t(usedByKey(s.used_by), { bots: bots(s.used_by), count: s.used_by.length })}</span>
            </button>
          </li>
        ))}
      </ul>
    </>
  );
}
