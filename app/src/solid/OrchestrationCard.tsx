import { t } from "./i18n";
import ReceiptDetails, { receiptDecisions } from "./ReceiptDetails";

import type { Orchestration } from "../api";
import { orchestrationProgress } from "../orchestration";
import { useProjectApi } from "./context";
import { createAction } from "./actions";

export function OrchestrationSummary(props: {
  run: Orchestration;
  onTask?: (key: string) => void;
  onError: (e: unknown) => void;
}) {
  const api = useProjectApi();
  const { busy, act } = createAction(props.onError);
  return (
    <div class="orchestration-summary">
      <p>{t("orchestration.progress", orchestrationProgress(props.run))}</p>
      <p class="muted">{t("orchestration.breakdown", orchestrationProgress(props.run))}</p>
      <ul>
        {props.run.tasks.map((task) => (
          <li>
            <button class="link-button" onClick={() => props.onTask?.(task.spec.key)} disabled={!props.onTask}>
              {task.spec.title}
            </button>
            <span class="muted"> · {t(`orchestration.state.${task.state}`)}</span>
          </li>
        ))}
      </ul>
      {props.run.final_message_id && (
        <ReceiptDetails
          receipts={props.run.final_receipts}
          decisions={receiptDecisions(props.run)}
          messageId={props.run.final_message_id}
          onError={props.onError}
        />
      )}
      {props.run.status === "active" && (
        <button disabled={busy()} onClick={() => act(() => api.cancelOrchestration(props.run.id))}>
          {t("orchestration.cancelProcess")}
        </button>
      )}
    </div>
  );
}
