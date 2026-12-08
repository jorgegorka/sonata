import { useTranslation } from "react-i18next";
import type { ImportReport } from "../api";
import { groupWritten, itemName } from "../configImport";
import { errorMessage } from "../errors";

/** `backupTexts` is the group of the backup notice's texts: a built-in pack's update also backs up the workflows it
 * removes, so a backup can come with nothing written. */
export default function ImportResult({ report, onClose, backupTexts = "config" }: {
  report: ImportReport;
  onClose: () => void;
  backupTexts?: "config" | "builtinPack";
}) {
  const { t } = useTranslation();
  return (
    <div className="config-panel">
      {report.written.length === 0 && !report.error && !report.backup && <p className="muted">{t("config.nothing")}</p>}
      {groupWritten(report.written).map((group) => (
        <div key={group.kind}>
          <strong>{t(`config.${group.kind}`)}</strong>
          <ul>
            {group.items.map((w) => (
              <li key={w.name}>
                {t(w.replaced ? "config.replaced" : "config.added")}: {itemName(group.kind, w.name)}
              </li>
            ))}
          </ul>
        </div>
      ))}
      {report.backup && (
        <p className="muted">
          {report.backup.kept_at
            ? t(`${backupTexts}.backupKept`, { path: report.backup.kept_at })
            : t(`${backupTexts}.backupTrash`, { file: report.backup.file_name })}
        </p>
      )}
      {report.error && <p className="error-text">{t("config.failed", { error: errorMessage(t, report.error) })}</p>}
      <div className="config-actions">
        <button onClick={onClose}>{t("config.close")}</button>
      </div>
    </div>
  );
}
