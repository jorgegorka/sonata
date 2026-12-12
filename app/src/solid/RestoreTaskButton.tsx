import { t } from "./i18n";
import { useProjectApi } from "./context";

import { createAction } from "./actions";

export default function RestoreTaskButton(props: {
  workItemId?: string;
  taskId: string;
  onError: (e: unknown) => void;
}) {
  const api = useProjectApi();

  const { busy, act } = createAction(props.onError);
  return (
    <button
      disabled={busy()}
      onClick={() =>
        act<unknown>(() =>
          props.workItemId ? api.archiveWorkItem(props.workItemId, false) : api.restoreSession(props.taskId),
        )
      }
    >
      {t("archive.restore")}
    </button>
  );
}
