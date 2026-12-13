import { createEffect } from "solid-js";
import { createSignal } from "solid-js";
import { t } from "./i18n";
import type { RecordedReceipt, WorkItem } from "../api";
import { useProjectApi } from "./context";
import ReceiptDetails, { type Decision } from "./ReceiptDetails";

export default function WorkItemReceipts(props: {
  item: WorkItem;
  items: WorkItem[];
  onError: (error: unknown) => void;
}) {
  const api = useProjectApi();
  const [records, setRecords] = createSignal<RecordedReceipt[] | null | undefined>();
  createEffect(
    () => props.item.result_message_id,
    () => {
      let live = true;
      setRecords(undefined);
      if (props.item.result_message_id)
        api
          .receiptRecords(props.item.result_message_id)
          .then((value) => {
            if (live) setRecords(value);
          })
          .catch((error: unknown) => {
            if (live) {
              setRecords(null);
              props.onError(error);
            }
          });
      return () => {
        live = false;
      };
    },
  );
  function content() {
    if (records() === undefined) return <p role="status">{t("receipt.loading")}</p>;
    if (records() === null)
      return (
        <p class="error" role="alert">
          {t("receipt.loadFailed")}
        </p>
      );
    const decisions = Object.fromEntries(
      records()!.flatMap<[string, Decision]>((r) => {
        const owner = props.items.find((w) => w.session_ids.includes(r.session_id));
        if (owner?.execution?.receipts?.some((current) => current.id === r.id))
          return [[r.id, { state: owner.execution.state, review: owner.execution.review }]];
        if (
          owner &&
          !owner.parent_id &&
          !owner.orchestration_id &&
          owner.result_message_id === props.item.result_message_id
        )
          return [[r.id, { topLevel: true, review: null }]];
        return [];
      }),
    );
    return (
      <ReceiptDetails
        receipts={records()!}
        decisions={decisions}
        messageId={props.item.result_message_id}
        onError={props.onError}
      />
    );
  }
  return <>{content()}</>;
}
