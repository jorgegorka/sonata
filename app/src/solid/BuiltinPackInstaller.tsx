import { onCleanup } from "solid-js";
import { createSignal } from "solid-js";
import { t } from "./i18n";
import type { BuiltinPackPreview, ImportProviders, ImportReport } from "../api";
import { useProjectApi } from "./context";
import { errorMessage } from "../errors";
import { groupPreview, itemName } from "../configImport";
import ImportProvidersForm from "./ImportProviders";
import ImportResult from "./ImportResult";

const PACK = "development-delivery";

export default function BuiltinPackInstaller(props: {
  disabled: boolean;
  onBusy: (busy: boolean) => void;
  onImported: () => void;
  onRun: (workflowId: string) => void;
}) {
  const api = useProjectApi();

  const [view, setView] = createSignal<BuiltinPackPreview | null>(null);
  const [providers, setProviders] = createSignal<ImportProviders>({});
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [changed, setChanged] = createSignal(false);
  const [report, setReport] = createSignal<ImportReport | null>(null);
  const [previewValid, setPreviewValid] = createSignal(false);
  let pending = false,
    alive = true;
  onCleanup(() => {
    alive = false;
  });
  function begin() {
    if (pending) return false;
    pending = true;
    setBusy(true);
    props.onBusy(true);
    setError(null);
    return true;
  }
  function end() {
    pending = false;
    if (alive) {
      setBusy(false);
      props.onBusy(false);
    }
  }
  function receive(next: BuiltinPackPreview) {
    setView(next);
    setProviders(
      Object.fromEntries(
        (next.preview.providers ?? []).flatMap((choice) =>
          choice.provider ? [[choice.handle, { provider: choice.provider, model: choice.model }]] : [],
        ),
      ),
    );
    setPreviewValid(true);
  }
  function close() {
    setView(null);
    setReport(null);
    setError(null);
    setChanged(false);
    setPreviewValid(false);
  }

  async function preview(next: ImportProviders = {}) {
    if (!begin()) return;
    setProviders(next);
    setPreviewValid(false);
    try {
      const result = await api.previewBuiltinPack(PACK, next);
      if (alive) {
        receive(result);
        setReport(null);
        setChanged(false);
      }
    } catch (err) {
      if (alive) setError(errorMessage(t, err));
    } finally {
      end();
    }
  }

  async function install() {
    if (!view() || !previewValid() || !begin()) return;
    const mode = view()!.changes.length ? "add_and_replace" : "add_new";
    setPreviewValid(false);
    try {
      const result = await api.installBuiltinPack(PACK, mode, view()!.preview.token, providers());
      if (!alive) return;
      receive(result.preview);
      if (result.outcome === "changed") {
        setChanged(true);
      } else {
        setReport(result.report);
        setChanged(false);
        props.onImported();
        if (!result.report.error && !result.preview.workflow_id) setError(t("builtinPack.incomplete"));
      }
    } catch (err) {
      if (alive) setError(errorMessage(t, err));
    } finally {
      end();
    }
  }

  const complete = () => !!view()?.workflow_id && !report()?.error;
  const replacing = () => !!view()?.changes.length;
  const allowed = () => (replacing() ? view()?.preview.can_replace : view()?.preview.can_add_new);
  const locked = () => busy() || props.disabled;
  return (
    <section
      class="config-panel builtin-pack"
      aria-label={t("builtinPack.title")}
      aria-busy={busy() ? "true" : "false"}
    >
      <h2>{t("builtinPack.title")}</h2>
      <p class="muted">{t("builtinPack.description")}</p>
      {!view() && (
        <div>
          <button disabled={locked()} onClick={() => void preview()}>
            {t("builtinPack.open")}
          </button>
        </div>
      )}
      {busy() && <p role="status">{t("builtinPack.working")}</p>}
      {error() && (
        <p class="error-text" role="alert">
          {error()}
        </p>
      )}
      {view() && (
        <>
          {complete() ? (
            <>
              <p role="status">{t(report() ? "builtinPack.installed" : "builtinPack.alreadyInstalled")}</p>
              <div class="config-actions">
                <button class="primary" disabled={locked()} onClick={() => props.onRun(view()!.workflow_id!)}>
                  {t("builtinPack.start")}
                </button>
                <button disabled={locked()} onClick={close}>
                  {t("config.close")}
                </button>
              </div>
            </>
          ) : (
            !report() && (
              <>
                <p class="muted">{t("builtinPack.requirements")}</p>
                <ImportProvidersForm
                  choices={view()!.preview.providers ?? []}
                  selections={providers()}
                  disabled={locked()}
                  allowEmpty={false}
                  onChange={(next) => void preview(next)}
                />
                {changed() && <p role="alert">{t("builtinPack.changed")}</p>}
                {replacing() && (
                  <div class="pack-conflicts">
                    <p>{t("builtinPack.replacementHint")}</p>
                    {view()!.changes.map((change) => (
                      <div>
                        <strong>{change.name}</strong>
                        {change.changed_fields.length > 0 && (
                          <p>
                            {change.changed_fields
                              .map((field) => t(`workflowTransfer.fields.${field === "def" ? "definition" : field}`))
                              .join(", ")}
                          </p>
                        )}
                        {change.changed_files.length > 0 && (
                          <details>
                            <summary>{t("workflowTransfer.files")}</summary>
                            <ul>
                              {change.changed_files.map((path) => (
                                <li>{path}</li>
                              ))}
                            </ul>
                          </details>
                        )}
                        {change.affected_projects.length > 0 && (
                          <p>{t("builtinPack.affectedProjects", { projects: change.affected_projects.join(", ") })}</p>
                        )}
                      </div>
                    ))}
                  </div>
                )}
                {view()!.retired.length > 0 && (
                  <p>{t("builtinPack.retired", { workflows: view()!.retired.join(", ") })}</p>
                )}
                {view()!.unused.length > 0 && (
                  <p class="muted">
                    {t("builtinPack.unused", {
                      bots: view()!
                        .unused.map((handle) => `@${handle}`)
                        .join(", "),
                    })}
                  </p>
                )}
                {/* A warning: the admin may update anyway. */}
                {view()!.old_tasks.length > 0 && (
                  <p class="error-text" role="alert">
                    {t("builtinPack.oldBatches", {
                      tasks: view()!
                        .old_tasks.map((task) => (task.project ? `${task.title} (${task.project})` : task.title))
                        .join(", "),
                    })}
                  </p>
                )}
                <details>
                  <summary>
                    {t("builtinPack.contents", {
                      workflows: view()!.preview.workflows.length,
                      bots: view()!.preview.bots.length,
                      skills: view()!.preview.skills.length,
                    })}
                  </summary>
                  {groupPreview(view()!.preview).map((group) => (
                    <div>
                      <h3>{t(`config.${group.kind}`)}</h3>
                      <ul>
                        {[...group.added, ...group.here, ...group.cant].map((item) => (
                          <li>
                            {itemName(group.kind, item.name)}
                            {item.target && item.target !== item.name && (
                              <span class="muted"> {t("config.as", { name: itemName(group.kind, item.target) })}</span>
                            )}
                            {item.status.kind === "invalid" && (
                              <span class="error-text"> — {errorMessage(t, item.status)}</span>
                            )}
                          </li>
                        ))}
                      </ul>
                    </div>
                  ))}
                </details>
                <div class="config-actions">
                  <button
                    class="primary"
                    disabled={locked() || !previewValid() || !allowed()}
                    onClick={() => void install()}
                  >
                    {t(replacing() ? "builtinPack.replace" : "builtinPack.install")}
                  </button>
                  {!previewValid() && (
                    <button disabled={locked()} onClick={() => void preview(providers())}>
                      {t("builtinPack.retry")}
                    </button>
                  )}
                  <button disabled={locked()} onClick={close}>
                    {t("config.cancel")}
                  </button>
                </div>
              </>
            )
          )}
          {report() && (
            <>
              <ImportResult report={report()!} onClose={close} backupTexts="builtinPack" />
              {!complete() && (
                <div>
                  <button disabled={locked()} onClick={() => void preview(providers())}>
                    {t("builtinPack.retry")}
                  </button>
                </div>
              )}
            </>
          )}
        </>
      )}
    </section>
  );
}
