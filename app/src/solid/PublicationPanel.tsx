import { onSettled, onCleanup, Show } from "solid-js";
import { createRead, subscribe } from "./resources";
import { createSignal } from "solid-js";
import { t } from "./i18n";
import { ask } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { type BranchPublication, type DeliveryPublication, type PublicationView, type WorkItem } from "../api";
import { errorMessage } from "../errors";
import { useProjectApi } from "./context";
import { forgeLink, newest } from "../publication";
import { Button } from "./ui";

/** A draft pull request's record: a finished delivery's own, or the one of the project's branch. */
type PullRequestRecord = DeliveryPublication | BranchPublication;

interface Props<T extends PullRequestRecord> {
  /** It may offer to open or update its draft pull request (`DeliveryGlance.publishable`, `ProjectBranchView.publishable`). */
  publishable: boolean;
  /** What Sonata's last attempt did, as the view last read it. */
  publication: T | null;
  /** Asks the engine to open or update it; `confirmCreate` once the PM confirmed opening one after an uncertain attempt
   * found none. */
  publish: (confirmCreate: boolean) => Promise<T>;
  onError: (e: unknown) => void;
}

/** What the PM's last attempt from here answered: the record it gave back, or the engine's refusal, with when the record
 * the PM saw was written. A refusal stands until Sonata writes a newer record. */
interface Answer<T extends PullRequestRecord> {
  publication: T | null;
  refused: { error: unknown } | null;
  since: string | null;
}

/** A draft pull request: the PM's button to open it, or to bring the project branch's up to date, and what became of it.
 * Opening and updating are never automatic. Its link opens in the user's browser only on the forge's own host
 * (`forgeLink`). Every text is Sonata's: the engine builds the pull request from its own facts and the requests, and no
 * bot's words are shown here. */
export default function PublicationPanel<T extends PullRequestRecord>(props: Props<T>) {
  const [answer, setAnswer] = createSignal<Answer<T> | null>(null);
  const [busy, setBusy] = createSignal(false);
  let mounted = true;
  let submitting = false;
  onCleanup(() => {
    mounted = false;
  });
  function panel() {
    const record: PullRequestRecord | null = newest(props.publication, answer()?.publication ?? null);
    const refused = answer()?.refused && (record?.updated_at ?? null) === answer()!.since ? answer()!.refused : null;
    const state = record?.state;
    const opening = busy() || state === "pushing" || state === "creating" || state === "editing";
    const open = !refused && (state === "created" || state === "found" || state === "updated");
    // A pull request is there: an attempt brings it up to date rather than opening one.
    const updating =
      record != null && "number" in record && record.number != null && state !== "merged" && state !== "closed";
    // The finished deliveries on the branch that its open pull request lacks: one at least while it lacks the newest
    // reviewed commit. A delivery's own pull request is never updated.
    const lacks = record && open && "unpublished" in record ? Math.max(record.unpublished, record.behind ? 1 : 0) : 0;
    // The PM's last click found the branch's pull request with nothing new, and changed nothing: its answer, or the view's
    // record of that same write. A delivery that finished since makes it lack one again, which the panel says instead.
    const sent = answer()?.publication;
    const unchanged =
      open &&
      lacks === 0 &&
      sent != null &&
      "unchanged" in sent &&
      sent.unchanged === true &&
      record?.updated_at === sent.updated_at;

    /** Asks the engine to open it. After an uncertain attempt Sonata looks first, and when the forge lists no pull request for
     * the branch it opens one only once the PM confirms. */
    async function publish() {
      if (submitting) return;
      submitting = true;
      setBusy(true);
      const since = record?.updated_at ?? null;
      try {
        for (let confirmed = false; ;) {
          const got = await props.publish(confirmed);
          if (!mounted) return;
          setAnswer({ publication: { ...got, confirm_create: false }, refused: null, since });
          if (!got.confirm_create || confirmed) return;
          confirmed = await ask(t("publication.confirmCreate"), {
            title: t("publication.open"),
            okLabel: t("publication.open"),
            cancelLabel: t("createBot.cancel"),
          });
          if (!confirmed || !mounted) return;
        }
      } catch (error) {
        if (mounted) setAnswer({ publication: null, refused: { error }, since });
      } finally {
        submitting = false;
        if (mounted) setBusy(false);
      }
    }

    if (!props.publishable && !record && !refused && !busy()) return null;
    const forge = record ? t(`deliverySetup.forge_${record.forge}`) : "";
    const reason = (error: unknown) => t("publication.failed", { reason: errorMessage(t, error) });
    return (
      <div class="delivery-publication">
        {/* While an attempt runs, the button says so, in place of what the last one did. */}
        {opening ? null : refused ? (
          <p class="delivery-publication-state failed" role="alert">
            {reason(refused.error)}
          </p>
        ) : (
          record && (
            <>
              {/* A click that found nothing new says so, rather than what an earlier attempt did. */}
              {unchanged ? (
                <p class="delivery-publication-state unchanged">{t("publication.unchanged")}</p>
              ) : (
                <>
                  {state === "created" && <p class="delivery-publication-state created">{t("publication.opened")}</p>}
                  {state === "found" && <p class="delivery-publication-state found">{t("publication.found")}</p>}
                  {/* "Updated" reads as current: only while the pull request lacks nothing, so never beside Update pull request. */}
                  {state === "updated" && lacks === 0 && (
                    <p class="delivery-publication-state updated">{t("publication.updated")}</p>
                  )}
                  {open && record.behind && <p class="delivery-publication-behind">{t("publication.behind")}</p>}
                  {/* A branch's open pull request says whether it has every finished delivery, or how many it lacks, as its button
           counts them. */}
                  {open && "unpublished" in record && lacks === 0 && <p class="muted">{t("publication.upToDate")}</p>}
                  {open && "unpublished" in record && record.unpublished > 0 && (
                    <p class="delivery-publication-missing">
                      {t("publication.missing", { count: record.unpublished })}
                    </p>
                  )}
                </>
              )}
              {state === "failed" && <p class="delivery-publication-state failed">{reason(record.error)}</p>}
              {state === "uncertain" && (
                <p class="delivery-publication-state uncertain">{t("publication.uncertain", { forge })}</p>
              )}
              {/* The branch's pull request is over: the next deliveries go on a new branch, which the PM starts. */}
              {state === "merged" && <p class="delivery-publication-state merged">{t("publication.merged")}</p>}
              {state === "closed" && (
                <p class="delivery-publication-state closed">{t("publication.closed", { forge })}</p>
              )}
              {record.url && (
                <ForgeLink
                  url={record.url}
                  repository={record.repository}
                  label={t("publication.view", { forge })}
                  onError={props.onError}
                />
              )}
            </>
          )
        )}
        {opening ? (
          <Button disabled aria-busy="true">
            {t(updating || (busy() && open) ? "publication.updating" : "publication.opening")}
          </Button>
        ) : !props.publishable ? null : open ? (
          lacks > 0 && <Button onClick={() => void publish()}>{t("publication.update", { count: lacks })}</Button>
        ) : (
          state !== "merged" && (
            <Button onClick={() => void publish()}>
              {t(record || refused ? "publication.tryAgain" : "publication.open")}
            </Button>
          )
        )}
      </div>
    );
  }
  return <>{panel()}</>;
}

/** The pull request's address: a link that opens in the user's browser when it is an https address on the forge's own
 * host, else the address as plain text. */
export function ForgeLink(props: { url: string; repository: string; label: string; onError: (e: unknown) => void }) {
  const href = forgeLink(props.url, props.repository);
  if (!href) return <p class="delivery-publication-url muted">{props.url}</p>;
  return (
    <p class="delivery-publication-url">
      <a
        href={href}
        onClick={(event) => {
          event.preventDefault();
          void openUrl(href).catch(props.onError);
        }}
      >
        {props.label}
      </a>
    </p>
  );
}

/** A finished delivery's draft pull request in its task: read as the Overview's card reads it, and again whenever the
 * project's tasks change, which each step of an attempt tells. */
export function TaskPublication(props: { item: WorkItem; onError: (e: unknown) => void }) {
  const api = useProjectApi();
  const [view, setView] = createSignal<PublicationView | null>(null);
  const { refresh } = createRead(() => api.getDeliveryPublication(props.item.id), setView, props.onError);
  onSettled(() => {
    void refresh();
    return subscribe(
      api.onUiEvent,
      (event) => {
        if (event.type === "work_items_changed") void refresh();
      },
      props.onError,
    );
  });
  return (
    <Show when={view()}>
      {(current) => (
        <PublicationPanel
          publishable={current().publishable}
          publication={current().publication}
          publish={(confirmCreate) => api.publishDelivery(props.item.id, confirmCreate)}
          onError={props.onError}
        />
      )}
    </Show>
  );
}
/** Whether a task may have a draft pull request: a delivery's root task, finished, that a workflow ran. */
export const mayPublish = (item: WorkItem) =>
  !item.parent_id && item.state === "finished" && item.workflow_run_id !== null;
