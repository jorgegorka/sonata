import { createSignal } from "solid-js";
import i18n, { t } from "./i18n";
import { ask } from "@tauri-apps/plugin-dialog";
import type { EarlierBranch, ProjectBranchView } from "../api";
import { errorMessage } from "../errors";
import { useProjectApi } from "./context";
import type { Translate } from "../state";
import PublicationPanel, { ForgeLink } from "./PublicationPanel";
import { Button, withCode } from "./ui";

interface Props {
  /** The branch the project's deliveries take turns on; null when it has none. */
  branch: ProjectBranchView | null;
  /** The branches the project left for a new one that hold finished deliveries, or whose pull request has an address. */
  earlier: EarlierBranch[];
  /** Reads the Overview again after a change the PM made here. */
  onChanged: () => void;
  onError: (e: unknown) => void;
}

/** The project's branch, above its deliveries: how many finished deliveries are on it, which delivery works on it now, its
 * draft pull request, which the PM opens and updates, and Start a new branch. None of it is automatic. Below, folded, the
 * earlier branches that hold finished deliveries, each with when it was put away, which tells two of them apart, and its pull
 * request when it has one, so that no delivery's work drops out of sight with its branch. A branch's name, folder and
 * Sonata's own error are for whoever set up the project, under Details. Nothing shows when the project has no branch and
 * never had one, as with separate copies off from the start. */
export default function ProjectBranchPanel(props: Props) {
  return (
    <>
      {(props.branch || props.earlier.length > 0) && (
        <section class="overview-branch" aria-label={t("overview.branch.title")}>
          <div class="overview-section-heading">
            <h2>{t("overview.branch.title")}</h2>
          </div>
          <p class="muted">{t("overview.branch.intro")}</p>
          {props.branch && <CurrentBranch branch={props.branch} onChanged={props.onChanged} onError={props.onError} />}
          {props.earlier.length > 0 && (
            <details class="overview-branch-earlier">
              <summary>{t("overview.branch.earlier")}</summary>
              <ul class="overview-task-list">
                {props.earlier.map((left) => (
                  <li class="overview-task overview-branch-left">
                    {left.retired_at && (
                      <p class="overview-branch-left-when">
                        {t("overview.branch.putAway", { date: putAwayDate(left.retired_at, i18n.language) })}
                      </p>
                    )}
                    <p class="muted">{deliveriesText(left.deliveries, t)}</p>
                    {left.publication?.url && (
                      <ForgeLink
                        url={left.publication.url}
                        repository={left.publication.repository}
                        label={t("publication.view", { forge: t(`deliverySetup.forge_${left.publication.forge}`) })}
                        onError={props.onError}
                      />
                    )}
                    {left.branch && (
                      <details>
                        <summary>{t("overview.copyKeptDetails")}</summary>
                        <p class="muted">{withCode(t, "overview.branch.name", "branch", [left.branch])}</p>
                      </details>
                    )}
                  </li>
                ))}
              </ul>
            </details>
          )}
        </section>
      )}
    </>
  );
}

/** When an earlier branch was put away, in the UI's language, as a task's runs are dated. */
function putAwayDate(iso: string, locale: string): string {
  return new Date(iso).toLocaleString(locale, { dateStyle: "medium", timeStyle: "short" });
}

/** How many finished deliveries a branch holds. A delivery that works on it now is not one yet, though its commits are
 * there, so the count says "finished" and stays true while it works. */
function deliveriesText(count: number, t: Translate): string {
  return count > 0 ? t("overview.branch.deliveries", { count }) : t("overview.branch.none");
}

function CurrentBranch(props: { branch: ProjectBranchView; onChanged: () => void; onError: (e: unknown) => void }) {
  const api = useProjectApi();
  const [busy, setBusy] = createSignal(false);
  const [refused, setRefused] = createSignal<unknown>(null);
  const publication = () => props.branch.publication;
  // The finished deliveries its pull request lacks; all of them while it has none Sonata could open.
  const unpublished = () =>
    publication() ? publication()!.unpublished : props.branch.publishable ? props.branch.deliveries : 0;

  /** Puts this branch away once the PM confirms: the next delivery starts a new one from the base branch's tip. */
  async function startNew() {
    if (busy()) return;
    const warning = unpublished() > 0 ? ` ${t("overview.branch.startNewUnpublished", { count: unpublished() })}` : "";
    const sure = await ask(t("overview.branch.startNewConfirm", { base: props.branch.base_branch }) + warning, {
      title: t("overview.branch.startNew"),
      kind: "warning",
      okLabel: t("overview.branch.startNew"),
      cancelLabel: t("createBot.cancel"),
    });
    if (!sure) return;
    setBusy(true);
    setRefused(null);
    try {
      await api.startNewProjectBranch(props.branch.id);
      props.onChanged();
    } catch (error) {
      setRefused(error);
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <p>{deliveriesText(props.branch.deliveries, t)}</p>
      {props.branch.working && (
        <p class="muted overview-branch-working">{t("overview.branch.working", { title: props.branch.working })}</p>
      )}
      {props.branch.problem ? (
        <p class="warning-text">{t("overview.branch.problem")}</p>
      ) : (
        props.branch.status === "retiring" && <p class="muted">{t("overview.branch.retiring")}</p>
      )}
      <PublicationPanel
        publishable={props.branch.publishable}
        publication={publication()}
        publish={(confirmCreate) => api.publishProjectBranch(props.branch.id, confirmCreate)}
        onError={props.onError}
      />
      {/* Only the PM starts a new branch, never while a delivery works on this one or waits for Keep or Discard. */}
      {props.branch.status === "ready" && (
        <div class="actions start">
          <Button disabled={busy() || props.branch.busy} onClick={() => void startNew()}>
            {t("overview.branch.startNew")}
          </Button>
        </div>
      )}
      {refused() != null && (
        <p class="error-text" role="alert">
          {errorMessage(t, refused())}
        </p>
      )}
      {/* The branch's name and folder help whoever set up the project find it; Sonata's error names folders and Git. */}
      {(props.branch.branch || props.branch.path || props.branch.problem) && (
        <details>
          <summary>{t("overview.copyKeptDetails")}</summary>
          {props.branch.problem && <p class="muted">{props.branch.problem}</p>}
          {props.branch.branch && (
            <p class="muted">{withCode(t, "overview.branch.name", "branch", [props.branch.branch])}</p>
          )}
          {props.branch.path && (
            <p class="muted">{withCode(t, "overview.copyKeptFolder", "folder", [props.branch.path])}</p>
          )}
        </details>
      )}
    </>
  );
}
