import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { RecordedReceipt, WorkItem } from "../api";
import { useProjectApi } from "../projectContext";
import ReceiptDetails, { type Decision } from "./ReceiptDetails";

export default function WorkItemReceipts({ item, items, onError }: {
  item: WorkItem; items: WorkItem[]; onError: (error: unknown) => void;
}) {
  const { t } = useTranslation();
  const api = useProjectApi();
  const [records, setRecords] = useState<RecordedReceipt[] | null | undefined>();
  const errorRef = useRef(onError); errorRef.current = onError;
  useEffect(() => {
    let live = true; setRecords(undefined);
    if (item.result_message_id) api.receiptRecords(item.result_message_id).then((value) => {
      if (live) setRecords(value);
    }).catch((error: unknown) => { if (live) { setRecords(null); errorRef.current(error); } });
    return () => { live = false; };
  }, [item.result_message_id, api]);
  if (records === undefined) return <p role="status">{t("receipt.loading")}</p>;
  if (records === null) return <p className="error" role="alert">{t("receipt.loadFailed")}</p>;
  const decisions = Object.fromEntries(records.flatMap<[string, Decision]>((r) => {
    const owner = items.find((w) => w.session_ids.includes(r.session_id));
    if (owner?.execution?.receipts?.some((current) => current.id === r.id)) return [[r.id, { state: owner.execution.state, review: owner.execution.review }]];
    if (owner && !owner.parent_id && !owner.orchestration_id && owner.result_message_id === item.result_message_id) return [[r.id, { topLevel: true, review: null }]];
    return [];
  }));
  return <ReceiptDetails receipts={records} decisions={decisions} messageId={item.result_message_id} onError={onError} />;
}
