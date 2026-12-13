import { Show } from "solid-js";
import i18n from "./i18n";
import { createSignal, createEffect } from "solid-js";
import { t } from "./i18n";
import { EditorSection, PageHeader } from "./ui";
import { useProjectApi } from "./context";

import { open, save } from "@tauri-apps/plugin-dialog";
import { type AppSettings, type ImportPreview, type ProviderStatus } from "../api";
import { exportFileName } from "../configImport";

import { LANGUAGES, nativeName } from "../language";
import HerdrCheck from "./HerdrCheck";
import ImportPanel from "./ImportPanel";
import ProviderChecks from "./ProviderChecks";

interface Props {
  providers: ProviderStatus[] | null;
  onCheckProviders: () => void;
  onBotsChanged: () => void;
  onError: (error: unknown) => void;
  onPersonalize?: () => void;
}

export default function SettingsView(props: Props) {
  const api = useProjectApi();

  const [settings, setSettings] = createSignal<AppSettings | null>(null);
  const [hopLimit, setHopLimit] = createSignal("");
  const [saved, setSaved] = createSignal(false);
  const [pendingUpdates, setPendingUpdates] = createSignal<boolean | null>(null);
  const [checkoutKept, setCheckoutKept] = createSignal<string[] | null>(null);

  const [exported, setExported] = createSignal<string | null>(null);
  const [importing, setImporting] = createSignal<{ path: string; preview: ImportPreview } | null>(null);

  const [configBusy, setConfigBusy] = createSignal(false);

  createEffect(
    () => props.onError,
    () => {
      api
        .getSettings()
        .then((s) => {
          setSettings(s);
          setHopLimit(String(s.hop_limit));
        })
        .catch(props.onError);
    },
  );

  async function saveHopLimit(e: SubmitEvent) {
    e.preventDefault();
    setSaved(false);
    const limit = Number(hopLimit());
    if (!Number.isInteger(limit)) {
      props.onError({ code: "hopLimitRange", params: { min: "1", max: "100" } });
      return;
    }
    try {
      await api.setHopLimit(limit);
      setSaved(true);
    } catch (err) {
      props.onError(err);
    }
  }

  async function chooseCheckout() {
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        defaultPath: settings()?.project_folder ?? undefined,
      });
      if (typeof picked !== "string") return;
      setCheckoutKept(null);
      const kept = await api.setProjectFolder(picked);
      setSettings((s) => s && { ...s, project_folder: picked });
      setCheckoutKept(kept);
      props.onBotsChanged();
    } catch (err) {
      props.onError(err);
    }
  }

  function configFilters() {
    return [{ name: t("config.fileFilter"), extensions: ["yaml", "yml"] }];
  }

  async function exportConfig() {
    try {
      const path = await save({ defaultPath: exportFileName(new Date()), filters: configFilters() });
      if (typeof path !== "string") return;
      setImporting(null);
      setConfigBusy(true);
      const summary = await api.exportConfig(path);
      const file = path.split("/").pop() ?? path;
      setExported(
        t("config.exported", {
          file,
          bots: summary.bots,
          skills: summary.skills,
          workflows: summary.workflows,
        }),
      );
    } catch (err) {
      props.onError(err);
    } finally {
      setConfigBusy(false);
    }
  }

  async function importConfig() {
    try {
      const path = await open({ multiple: false, directory: false, filters: configFilters() });
      if (typeof path !== "string") return;
      setConfigBusy(true);
      const preview = await api.previewConfigImport(path);
      setExported(null);

      setImporting({ path, preview });
    } catch (err) {
      props.onError(err);
    } finally {
      setConfigBusy(false);
    }
  }

  async function changeLanguage(choice: string) {
    try {
      const resolved = await api.setLanguage(choice);
      await i18n.changeLanguage(resolved);
      setSettings((s) => s && { ...s, language: choice, language_resolved: resolved });
    } catch (err) {
      props.onError(err);
    }
  }

  async function changeAutomaticUpdates(enabled: boolean) {
    setPendingUpdates(enabled);
    try {
      await api.setAutomaticUpdates(enabled);
      setSettings((s) => s && { ...s, automatic_updates: enabled });
    } catch (error) {
      props.onError(error);
    } finally {
      setPendingUpdates(null);
    }
  }

  return (
    <Show when={settings()}>
      <PageHeader title={t("settings.title")} />
      {props.onPersonalize && (
        <EditorSection title={t("onboarding.personalize")}>
          <p class="muted">{t("onboarding.returnHint")}</p>
          <div>
            <button onClick={props.onPersonalize}>{t("onboarding.personalize")}</button>
          </div>
        </EditorSection>
      )}
      <EditorSection title={t("settings.languageTitle")}>
        <label class="inline-label">
          {t("settings.language")}
          <select value={settings()!.language} onChange={(e) => void changeLanguage(e.currentTarget.value)}>
            <option value="system">
              {t("settings.systemLanguage", { name: nativeName(settings()!.language_system) })}
            </option>
            {LANGUAGES.map((code) => (
              <option value={code}>{nativeName(code)}</option>
            ))}
          </select>
        </label>
        <p class="muted">{t("settings.languageHint")}</p>
      </EditorSection>
      <EditorSection title={t("updates.title")}>
        <label class="updates-checkbox">
          <input
            type="checkbox"
            checked={pendingUpdates() ?? settings()!.automatic_updates}
            disabled={pendingUpdates() !== null}
            aria-describedby="automatic-updates-hint"
            onChange={(event) => void changeAutomaticUpdates(event.target.checked)}
          />
          {t("updates.automatic")}
        </label>
        <p class="muted" id="automatic-updates-hint">
          {t("updates.hint")}
        </p>
      </EditorSection>
      <EditorSection title={t("settings.teamTitle")}>
        <form class="inline-form" onSubmit={saveHopLimit}>
          <label>
            {t("settings.hopLimit")}
            <input
              type="number"
              min={1}
              max={100}
              value={hopLimit()}
              onInput={(e) => {
                setHopLimit(e.currentTarget.value);
                setSaved(false);
              }}
            />
          </label>
          <button type="submit">{t("settings.save")}</button>
          {saved() && <span class="muted">{t("settings.saved")}</span>}
        </form>
        <p class="muted">{t("settings.hopLimitHint")}</p>
      </EditorSection>
      <EditorSection title={t("setup.toolsTitle")}>
        <ProviderChecks providers={props.providers} onCheck={props.onCheckProviders} />
        <HerdrCheck onError={props.onError} />
      </EditorSection>
      <EditorSection title={t("settings.foldersTitle")}>
        <div class="folder-row">
          <strong>{t("settings.botsFolder")}</strong>
          <span class="path">{settings()!.bots_root}</span>
          <button onClick={() => void api.openBotsFolder().catch(props.onError)}>{t("settings.show")}</button>
        </div>
        <div class="folder-row">
          <strong>{t("settings.logsFolder")}</strong>
          <span class="path">{settings()!.logs_dir}</span>
          <button onClick={() => void api.openLogsFolder().catch(props.onError)}>{t("settings.show")}</button>
        </div>
        <div class="folder-row">
          <strong>{t("settings.projectFolder")}</strong>
          <span class="path">{settings()!.project_folder ?? t("setup.projectNone")}</span>
          <button onClick={() => void chooseCheckout()}>{t("setup.chooseCheckout")}</button>
          {settings()!.project_folder && (
            <button onClick={() => void api.openProjectFolder().catch(props.onError)}>{t("settings.show")}</button>
          )}
          {checkoutKept() &&
            (checkoutKept()!.length === 0 ? (
              <span class="muted">{t("settings.saved")}</span>
            ) : (
              <span class="muted">
                {t("settings.projectKept", {
                  bots: checkoutKept()!
                    .map((handle) => `@${handle}`)
                    .join(", "),
                })}
              </span>
            ))}
        </div>
        <p class="muted">{t("settings.projectHint")}</p>
      </EditorSection>
      <EditorSection title={t("config.title")}>
        <p class="muted">{t("projects.sharedSkills")}</p>
        <div class="folder-row">
          <button disabled={configBusy()} onClick={() => void exportConfig()}>
            {t("projects.export")}
          </button>
          <button disabled={configBusy()} onClick={() => void importConfig()}>
            {t("projects.import")}
          </button>
        </div>
        <Show
          when={importing()}
          keyed
          fallback={exported() ? <p class="muted">{exported()}</p> : <p class="muted">{t("config.hint")}</p>}
        >
          {(selection) => (
            <ImportPanel
              path={selection.path}
              preview={selection.preview}
              busy={configBusy()}
              onBusy={setConfigBusy}
              onClose={() => setImporting(null)}
              onImported={props.onBotsChanged}
              onError={props.onError}
            />
          )}
        </Show>
      </EditorSection>
    </Show>
  );
}
