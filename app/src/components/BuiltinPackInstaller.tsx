import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { BuiltinPackPreview, ImportProviders, ImportReport } from "../api";
import { useProjectApi } from "../projectContext";
import { errorMessage } from "../errors";
import { groupPreview, itemName } from "../configImport";
import ImportProvidersForm from "./ImportProviders";
import ImportResult from "./ImportResult";

const PACK = "development-delivery";

export default function BuiltinPackInstaller({ disabled, onBusy, onImported, onRun }: {
  disabled: boolean;
  onBusy: (busy: boolean) => void;
  onImported: () => void;
  onRun: (workflowId: string) => void;
}) {
  const api = useProjectApi();
  const { t } = useTranslation();
  const [view, setView] = useState<BuiltinPackPreview | null>(null);
  const [providers, setProviders] = useState<ImportProviders>({});
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [changed, setChanged] = useState(false);
  const [report, setReport] = useState<ImportReport | null>(null);
  const [previewValid, setPreviewValid] = useState(false);
  const pending = useRef(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  function begin() {
    if (pending.current) return false;
    pending.current = true;
    setBusy(true);
    onBusy(true);
    setError(null);
    return true;
  }
  function end() {
    pending.current = false;
    if (alive.current) { setBusy(false); onBusy(false); }
  }
  function receive(next: BuiltinPackPreview) {
    setView(next);
    setProviders(Object.fromEntries((next.preview.providers ?? []).flatMap(choice =>
      choice.provider ? [[choice.handle, { provider: choice.provider, model: choice.model }]] : [])));
    setPreviewValid(true);
  }
  function close() {
    setView(null); setReport(null); setError(null); setChanged(false); setPreviewValid(false);
  }

  async function preview(next: ImportProviders = {}) {
    if (!begin()) return;
    setProviders(next);
    setPreviewValid(false);
    try {
      const result = await api.previewBuiltinPack(PACK, next);
      if (alive.current) { receive(result); setReport(null); setChanged(false); }
    } catch (err) {
      if (alive.current) setError(errorMessage(t, err));
    } finally { end(); }
  }

  async function install() {
    if (!view || !previewValid || !begin()) return;
    const mode = view.changes.length ? "add_and_replace" : "add_new";
    setPreviewValid(false);
    try {
      const result = await api.installBuiltinPack(PACK, mode, view.preview.token, providers);
      if (!alive.current) return;
      receive(result.preview);
      if (result.outcome === "changed") {
        setChanged(true);
      } else {
        setReport(result.report);
        setChanged(false);
        onImported();
        if (!result.report.error && !result.preview.workflow_id) setError(t("builtinPack.incomplete"));
      }
    } catch (err) {
      if (alive.current) setError(errorMessage(t, err));
    } finally { end(); }
  }

  const complete = !!view?.workflow_id && !report?.error;
  const replacing = !!view?.changes.length;
  const allowed = replacing ? view?.preview.can_replace : view?.preview.can_add_new;
  const locked = busy || disabled;
  return <section className="config-panel builtin-pack" aria-label={t("builtinPack.title")} aria-busy={busy}>
    <h2>{t("builtinPack.title")}</h2>
    <p className="muted">{t("builtinPack.description")}</p>
    {!view && <div><button disabled={locked} onClick={() => void preview()}>{t("builtinPack.open")}</button></div>}
    {busy && <p role="status">{t("builtinPack.working")}</p>}
    {error && <p className="error-text" role="alert">{error}</p>}
    {view && <>
      {complete ? <>
        <p role="status">{t(report ? "builtinPack.installed" : "builtinPack.alreadyInstalled")}</p>
        <div className="config-actions">
          <button className="primary" disabled={locked} onClick={() => onRun(view.workflow_id!)}>{t("builtinPack.start")}</button>
          <button disabled={locked} onClick={close}>{t("config.close")}</button>
        </div>
      </> : !report && <>
        <p className="muted">{t("builtinPack.requirements")}</p>
        <ImportProvidersForm choices={view.preview.providers ?? []} selections={providers} disabled={locked}
          allowEmpty={false} onChange={(next) => void preview(next)} />
        {changed && <p role="alert">{t("builtinPack.changed")}</p>}
        {replacing && <div className="pack-conflicts">
          <p>{t("builtinPack.replacementHint")}</p>
          {view.changes.map(change => <div key={`${change.kind}:${change.name}`}>
            <strong>{change.name}</strong>
            {change.changed_fields.length > 0 && <p>{change.changed_fields.map(field => t(`workflowTransfer.fields.${field === "def" ? "definition" : field}`)).join(", ")}</p>}
            {change.changed_files.length > 0 && <details><summary>{t("workflowTransfer.files")}</summary>
              <ul>{change.changed_files.map(path => <li key={path}>{path}</li>)}</ul>
            </details>}
            {change.affected_projects.length > 0 && <p>{t("builtinPack.affectedProjects", { projects: change.affected_projects.join(", ") })}</p>}
          </div>)}
        </div>}
        {view.retired.length > 0 && <p>{t("builtinPack.retired", { workflows: view.retired.join(", ") })}</p>}
        {view.unused.length > 0 && <p className="muted">{t("builtinPack.unused", { bots: view.unused.map(handle => `@${handle}`).join(", ") })}</p>}
        {/* A warning: the admin may update anyway. */}
        {view.old_tasks.length > 0 && <p className="error-text" role="alert">
          {t("builtinPack.oldBatches", { tasks: view.old_tasks.map(task => task.project ? `${task.title} (${task.project})` : task.title).join(", ") })}
        </p>}
        <details>
          <summary>{t("builtinPack.contents", { workflows: view.preview.workflows.length, bots: view.preview.bots.length, skills: view.preview.skills.length })}</summary>
          {groupPreview(view.preview).map(group => <div key={group.kind}>
            <h3>{t(`config.${group.kind}`)}</h3>
            <ul>{[...group.added, ...group.here, ...group.cant].map(item => <li key={item.name}>
              {itemName(group.kind, item.name)}
              {item.target && item.target !== item.name && <span className="muted"> {t("config.as", { name: itemName(group.kind, item.target) })}</span>}
              {item.status.kind === "invalid" && <span className="error-text"> — {errorMessage(t, item.status)}</span>}
            </li>)}</ul>
          </div>)}
        </details>
        <div className="config-actions">
          <button className="primary" disabled={locked || !previewValid || !allowed} onClick={() => void install()}>
            {t(replacing ? "builtinPack.replace" : "builtinPack.install")}
          </button>
          {!previewValid && <button disabled={locked} onClick={() => void preview(providers)}>{t("builtinPack.retry")}</button>}
          <button disabled={locked} onClick={close}>{t("config.cancel")}</button>
        </div>
      </>}
      {report && <>
        <ImportResult report={report} onClose={close} backupTexts="builtinPack" />
        {!complete && <div><button disabled={locked} onClick={() => void preview(providers)}>{t("builtinPack.retry")}</button></div>}
      </>}
    </>}
  </section>;
}
