import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ask } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ofOtherProject, type DeliveryPublication, type PublicationView, type WorkItem } from "../api";
import { errorMessage } from "../errors";
import { useProjectApi } from "../projectContext";
import { forgeLink, newest } from "../publication";
import { Button } from "./ui";

interface Props {
  taskId: string;
  /** The delivery may offer to open its draft pull request (`DeliveryGlance.publishable`). */
  publishable: boolean;
  /** What Sonata's last attempt did, as the view last read it. */
  publication: DeliveryPublication | null;
  onError: (e: unknown) => void;
}

/** What the PM's last attempt from here answered: the record it gave back, or the engine's refusal, with when the record
 * the PM saw was written. A refusal stands until Sonata writes a newer record. */
interface Answer { publication: DeliveryPublication | null; refused: { error: unknown } | null; since: string | null }

/** A finished delivery's draft pull request: the PM's button to open it, and what became of it. Opening it is never
 * automatic. Its link opens in the user's browser only on the forge's own host (`forgeLink`). Every text is Sonata's: the
 * engine builds the pull request from its own facts and the request, and no bot's words are shown here. */
export default function PublicationPanel({ taskId, publishable, publication, onError }: Props) {
  const { t } = useTranslation();
  const api = useProjectApi();
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [busy, setBusy] = useState(false);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const record = newest(publication, answer?.publication ?? null);
  const refused = answer?.refused && (record?.updated_at ?? null) === answer.since ? answer.refused : null;
  const opening = busy || record?.state === "pushing" || record?.state === "creating";
  const open = !refused && (record?.state === "created" || record?.state === "found");

  /** Asks the engine to open it. After an uncertain attempt Sonata looks first, and when the forge lists no pull request for
   * the branch it opens one only once the PM confirms. */
  async function publish() {
    if (busy) return;
    setBusy(true);
    const since = record?.updated_at ?? null;
    try {
      for (let confirmed = false; ;) {
        const got = await api.publishDelivery(taskId, confirmed);
        if (!mounted.current) return;
        setAnswer({ publication: { ...got, confirm_create: false }, refused: null, since });
        if (!got.confirm_create || confirmed) return;
        confirmed = await ask(t("publication.confirmCreate"), {
          title: t("publication.open"), okLabel: t("publication.open"), cancelLabel: t("createBot.cancel"),
        });
        if (!confirmed || !mounted.current) return;
      }
    } catch (error) {
      if (mounted.current) setAnswer({ publication: null, refused: { error }, since });
    } finally {
      if (mounted.current) setBusy(false);
    }
  }

  if (!publishable && !record && !refused && !busy) return null;
  const forge = record ? t(`deliverySetup.forge_${record.forge}`) : "";
  const reason = (error: unknown) => t("publication.failed", { reason: errorMessage(t, error) });
  return <div className="delivery-publication">
    {/* While an attempt runs, the button says so, in place of what the last one did. */}
    {opening ? null : refused ? <p className="delivery-publication-state failed" role="alert">{reason(refused.error)}</p>
      : record && <>
        {record.state === "created" && <p className="delivery-publication-state created">{t("publication.opened")}</p>}
        {record.state === "found" && <p className="delivery-publication-state found">{t("publication.found")}</p>}
        {record.state === "found" && record.behind && <p className="delivery-publication-behind">{t("publication.behind")}</p>}
        {record.state === "failed" && <p className="delivery-publication-state failed">{reason(record.error)}</p>}
        {record.state === "uncertain" && <p className="delivery-publication-state uncertain">{t("publication.uncertain", { forge })}</p>}
        {record.url && <ForgeLink url={record.url} repository={record.repository} label={t("publication.view", { forge })} onError={onError} />}
      </>}
    {opening ? <Button disabled aria-busy="true">{t("publication.opening")}</Button>
      : publishable && !open && <Button onClick={() => void publish()}>{t(record || refused ? "publication.tryAgain" : "publication.open")}</Button>}
  </div>;
}

/** The pull request's address: a link that opens in the user's browser when it is an https address on the forge's own
 * host, else the address as plain text. */
function ForgeLink({ url, repository, label, onError }: { url: string; repository: string; label: string; onError: (e: unknown) => void }) {
  const href = forgeLink(url, repository);
  if (!href) return <p className="delivery-publication-url muted">{url}</p>;
  return <p className="delivery-publication-url">
    <a href={href} onClick={(event) => { event.preventDefault(); void openUrl(href).catch(onError); }}>{label}</a>
  </p>;
}

/** A finished delivery's draft pull request in its task: read as the Overview's card reads it, and again whenever the
 * project's tasks change, which each step of an attempt tells. */
export function TaskPublication({ item, onError }: { item: WorkItem; onError: (e: unknown) => void }) {
  const api = useProjectApi();
  const [view, setView] = useState<PublicationView | null>(null);
  const errorRef = useRef(onError); errorRef.current = onError;
  useEffect(() => {
    let live = true, reads = 0;
    let stop: (() => void) | undefined;
    const read = () => {
      const at = ++reads;
      api.getDeliveryPublication(item.id).then((next) => { if (live && at === reads) setView(next); })
        .catch((e: unknown) => { if (live) errorRef.current(e); });
    };
    setView(null);
    read();
    api.onUiEvent((event) => { if (event.type === "work_items_changed" && !ofOtherProject(event, api.projectId)) read(); })
      .then((unlisten) => { if (live) stop = unlisten; else unlisten(); })
      .catch((e: unknown) => { if (live) errorRef.current(e); });
    return () => { live = false; stop?.(); };
  }, [api, item.id]);
  if (!view || (!view.publishable && !view.publication)) return null;
  return <PublicationPanel key={item.id} taskId={item.id} publishable={view.publishable} publication={view.publication} onError={onError} />;
}

/** Whether a task may have a draft pull request: a delivery's root task, finished, that a workflow ran. */
export const mayPublish = (item: WorkItem) => !item.parent_id && item.state === "finished" && item.workflow_run_id !== null;
