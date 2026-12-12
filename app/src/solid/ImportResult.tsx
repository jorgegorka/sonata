import { t } from "./i18n";
import type { ImportReport } from "../api";
import { groupWritten, itemName } from "../configImport";
import { errorMessage } from "../errors";

/** `backupTexts` is the group of the backup notice's texts: a built-in pack's update also backs up the workflows it
 * removes, so a backup can come with nothing written. */
export default function ImportResult(props: {
  report: ImportReport;
  onClose: () => void;
  backupTexts?: "config" | "builtinPack";
}) {
  return (
    <div class="config-panel">
      {props.report.written.length === 0 && !props.report.error && !props.report.backup && (
        <p class="muted">{t("config.nothing")}</p>
      )}
      {groupWritten(props.report.written).map((group) => (
        <div>
          <strong>{t(`config.${group.kind}`)}</strong>
          <ul>
            {group.items.map((w) => (
              <li>
                {t(w.replaced ? "config.replaced" : "config.added")}: {itemName(group.kind, w.name)}
              </li>
            ))}
          </ul>
        </div>
      ))}
      {props.report.backup && (
        <p class="muted">
          {props.report.backup.kept_at
            ? t(`${props.backupTexts ?? "config"}.backupKept`, { path: props.report.backup.kept_at })
            : t(`${props.backupTexts ?? "config"}.backupTrash`, { file: props.report.backup.file_name })}
        </p>
      )}
      {props.report.error && (
        <p class="error-text">{t("config.failed", { error: errorMessage(t, props.report.error) })}</p>
      )}
      <div class="config-actions">
        <button onClick={props.onClose}>{t("config.close")}</button>
      </div>
    </div>
  );
}
