import { useState } from "react";
import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";
import type { DeliveryProgress, ProjectOverview } from "../api";
import { useProjectApi } from "../projectContext";
import { errorMessage } from "../errors";
import { Button, Dialog, DialogHeader, Field } from "./ui";

export default function ConnectDelivery({ overview, delivery, onClose, onSaved }: {
  overview: ProjectOverview; delivery?: DeliveryProgress; onClose: () => void; onSaved: () => void;
}) {
  const { t } = useTranslation(); const api = useProjectApi();
  const roots = overview.items.filter(w => !w.parent_id || w.id === delivery?.link.root_task_id);
  const [root, setRoot] = useState(delivery?.link.root_task_id ?? "");
  const [title, setTitle] = useState(delivery?.link.title ?? "");
  const [ids, setIds] = useState(delivery?.link.task_ids ?? []);
  const [path, setPath] = useState<string | null>(delivery?.link.state_path ?? null);
  const [busy, setBusy] = useState(false); const [error, setError] = useState<unknown>(null);
  async function pick() {
    try { const file = await open({ multiple: false, filters: [{ name: "JSON", extensions: ["json"] }] }); if (typeof file === "string") setPath(file); }
    catch (e) { setError(e); }
  }
  async function save() {
    setBusy(true); setError(null);
    try { await api.connectDelivery({ root_task_id: root, title, task_ids: [...new Set([root, ...ids.filter(id => roots.some(w => w.id === id))])], state_path: path }); onSaved(); }
    catch (e) { setError(e); } finally { setBusy(false); }
  }
  return <Dialog labelledBy="connect-title" onRequestClose={() => { if (!busy) onClose(); }} className="connect-delivery">
    <DialogHeader id="connect-title" title={t("overview.connect")} icon="dependency" onClose={onClose} locked={busy} />
    <form onSubmit={e => { e.preventDefault(); void save(); }}>
      <p className="muted">{t("overview.connectHint")}</p>
      <Field label={t("overview.ownerTask")}><select required disabled={busy || !!delivery?.saved} value={root} onChange={e => {
        setRoot(e.target.value); setTitle(roots.find(w => w.id === e.target.value)?.title ?? ""); setPath(null);
      }}><option value="">{t("overview.chooseTask")}</option>{roots.map(w => <option key={w.id} value={w.id}>{w.title}</option>)}</select></Field>
      <Field label={t("overview.deliveryName")}><input required maxLength={200} disabled={busy} value={title} onChange={e => setTitle(e.target.value)} /></Field>
      <fieldset disabled={busy}><legend>{t("overview.relatedTasks")}</legend><div className="delivery-task-picker">
        {roots.filter(w => w.id !== root).map(w => <label key={w.id}><input type="checkbox" checked={ids.includes(w.id)} onChange={e => setIds(e.target.checked ? [...ids, w.id] : ids.filter(id => id !== w.id))} /><span>{w.title}</span></label>)}
      </div></fieldset>
      <div className="delivery-state-file"><strong>{t("overview.coordinatorState")}</strong><p className="muted">{t("overview.stateHint")}</p>
        {path && <p className="path">{path}</p>}
        <Button disabled={busy} onClick={() => void pick()}>{t("overview.chooseState")}</Button>
        {path && <Button disabled={busy} variant="ghost" onClick={() => setPath(null)}>{t("overview.removeState")}</Button>}
      </div>
      {error != null && <p className="error" role="alert">{errorMessage(t, error)}</p>}
      <div className="actions"><Button disabled={busy} onClick={onClose}>{t("createBot.cancel")}</Button><button className="primary" disabled={busy || !root || !title.trim()}>{t("overview.saveConnection")}</button></div>
    </form>
  </Dialog>;
}
