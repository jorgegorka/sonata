import { Show } from "solid-js";
import { createSignal } from "solid-js";
import { t } from "./i18n";
import { useProjectApi } from "./context";
import ImportResult from "./ImportResult";
import ImportProvidersForm from "./ImportProviders";
import type { ImportProviders } from "../api";

import { type ImportMode, type ImportPreview, type ImportReport, type PlannedItem } from "../api";
import { groupPreview, itemName, writes, type ConfigKind } from "../configImport";
import { errorMessage } from "../errors";

interface Props {
  path: string;
  preview: ImportPreview;
  busy: boolean;
  onBusy: (busy: boolean) => void;
  onClose: () => void;
  onImported: () => void;
  onError: (e: unknown) => void;
}

export default function ImportPanel(props: Props) {
  const api = useProjectApi();

  const [preview, setPreview] = createSignal(props.preview);
  let providerGeneration = 0;
  const [providerError, setProviderError] = createSignal(false);
  const [providers, setProviders] = createSignal<ImportProviders>({});
  const [changed, setChanged] = createSignal(false);
  const [report, setReport] = createSignal<ImportReport | null>(null);

  async function run(mode: ImportMode) {
    props.onBusy(true);
    try {
      const result = await api.importConfig(props.path, mode, preview().token, providers());
      if (result.outcome === "changed") {
        setPreview(result.preview);
        setChanged(true);
      } else {
        setReport(result.report);
        props.onImported();
      }
    } catch (err) {
      props.onError(err);
    } finally {
      props.onBusy(false);
    }
  }

  async function chooseProviders(next: ImportProviders) {
    const generation = ++providerGeneration;
    setProviders(next);
    setProviderError(false);
    props.onBusy(true);
    try {
      const nextPreview = await api.previewConfigImport(props.path, next);
      if (generation === providerGeneration) setPreview(nextPreview);
    } catch (error) {
      if (generation === providerGeneration) {
        setProviderError(true);
        props.onError(error);
      }
    } finally {
      if (generation === providerGeneration) props.onBusy(false);
    }
  }

  function renamed(kind: ConfigKind, item: PlannedItem) {
    const other = item.target !== "" && item.target !== item.name;
    return other ? t("config.as", { name: itemName(kind, item.target) }) : undefined;
  }

  function reason(item: PlannedItem) {
    const { status } = item;
    return status.kind === "invalid" ? errorMessage(t, { code: status.code, params: status.params }) : undefined;
  }

  function line(kind: ConfigKind, item: PlannedItem, ...extras: (string | undefined)[]) {
    const extra = extras.filter(Boolean).join(" · ");
    return (
      <li>
        {itemName(kind, item.name)}
        {extra && <span class="muted"> {extra}</span>}
      </li>
    );
  }

  return (
    <Show when={!report()} fallback={<ImportResult report={report()!} onClose={props.onClose} />}>
      <div class="config-panel">
        <ImportProvidersForm
          choices={preview().providers ?? []}
          selections={providers()}
          disabled={props.busy}
          onChange={(next) => void chooseProviders(next)}
        />
        {preview().can_add_new === false && preview().can_replace && <p>{t("config.resolveConflicts")}</p>}
        {changed() && <p class="error-text">{t("config.changed")}</p>}
        {groupPreview(preview()).map((group) => (
          <div>
            <strong>{t(`config.${group.kind}`)}</strong>
            {group.added.length > 0 && (
              <>
                <h3>{t("config.new")}</h3>
                <ul>{group.added.map((i) => line(group.kind, i, renamed(group.kind, i)))}</ul>
              </>
            )}
            {group.here.length > 0 && (
              <>
                <h3>{t("config.here")}</h3>
                <ul>
                  {group.here.map((i) =>
                    line(
                      group.kind,
                      i,
                      renamed(group.kind, i),
                      t(i.status.kind === "different" ? "config.different" : "config.unchanged"),
                    ),
                  )}
                </ul>
              </>
            )}
            {group.cant.length > 0 && (
              <>
                <h3>{t("config.cant")}</h3>
                <ul>{group.cant.map((i) => line(group.kind, i, reason(i)))}</ul>
              </>
            )}
          </div>
        ))}
        <p class="muted">{t("config.trust")}</p>
        <div class="config-actions">
          <button
            class="primary"
            disabled={
              props.busy || providerError() || preview().can_add_new === false || writes(preview(), "add_new") === 0
            }
            onClick={() => void run("add_new")}
          >
            {t("config.addNew")}
          </button>
          <button
            disabled={
              props.busy ||
              providerError() ||
              preview().can_replace === false ||
              writes(preview(), "add_and_replace") === 0
            }
            onClick={() => void run("add_and_replace")}
          >
            {t("config.addAndReplace")}
          </button>
          <button disabled={props.busy} onClick={props.onClose}>
            {t("config.cancel")}
          </button>
        </div>
      </div>
    </Show>
  );
}
