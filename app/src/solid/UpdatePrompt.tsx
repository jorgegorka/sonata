import { createAction } from "./actions";
import { createSignal, Show } from "solid-js";
import { t } from "./i18n";
import { Dialog } from "./ui";

import { updateIsVisible, updatesApi, type UpdateState } from "./updates";

export default function UpdatePrompt(props: { state: UpdateState; onError: (error: unknown) => void }) {
  const { busy, act } = createAction(props.onError);
  const [guide, setGuide] = createSignal(false);
  const phase = () => props.state.phase;
  const guided = () => props.state.installation === "arch" || props.state.installation === "extracted";
  const locked = () => busy() || ["downloading", "installing", "install_failed"].includes(phase());
  return (
    <Show when={updateIsVisible(props.state)}>
      <Dialog
        class="update-dialog"
        labelledBy="update-title"
        onRequestClose={() => {
          if (!locked()) void act(updatesApi.dismiss);
        }}
      >
        <div class="dialog-body">
          <h2 id="update-title">{t("updates.available", { version: props.state.version })}</h2>
          {phase() === "available" && <p>{t("updates.offer")}</p>}
          {phase() === "downloading" && (
            <div role="status" aria-live="polite">
              <p>{t("updates.downloading")}</p>
              <progress
                aria-label={t("updates.downloading")}
                max={props.state.total || undefined}
                value={props.state.total ? props.state.downloaded : undefined}
              />
            </div>
          )}
          {phase() === "ready" && (
            <>
              <p>{t("updates.ready")}</p>
              <p>{t("updates.restartHint")}</p>
            </>
          )}
          {phase() === "installing" && <p role="status">{t("updates.installing")}</p>}
          {phase() === "download_failed" && <p role="alert">{t("updates.downloadFailed")}</p>}
          {phase() === "install_failed" && <p role="alert">{t("updates.installFailed")}</p>}
          {guided() && guide() && (
            <p>
              {t(props.state.installation === "arch" ? "updates.archHint" : "updates.extractedHint", {
                version: props.state.version,
              })}
            </p>
          )}
        </div>
        <div class="dialog-footer update-actions">
          {phase() === "available" && !guided() && (
            <button class="primary" disabled={busy()} onClick={() => void act(updatesApi.download)}>
              {t("updates.download")}
            </button>
          )}
          {phase() === "available" && guided() && !guide() && (
            <button class="primary" disabled={busy()} onClick={() => setGuide(true)}>
              {t("updates.instructions")}
            </button>
          )}
          {phase() === "available" && guided() && guide() && (
            <button class="primary" disabled={busy()} onClick={() => void act(() => updatesApi.openLink(true))}>
              {t("updates.download")}
            </button>
          )}
          {phase() === "download_failed" && (
            <button class="primary" disabled={busy()} onClick={() => void act(updatesApi.download)}>
              {t("updates.retry")}
            </button>
          )}
          {phase() === "ready" && (
            <button class="primary" disabled={busy()} onClick={() => void act(updatesApi.install)}>
              {t("updates.restartInstall")}
            </button>
          )}
          {phase() === "install_failed" && (
            <button class="primary" disabled={busy()} onClick={() => void act(updatesApi.restart)}>
              {t("updates.restart")}
            </button>
          )}
          {!["installing", "install_failed"].includes(phase()) && (
            <button disabled={busy()} onClick={() => void act(() => updatesApi.openLink())}>
              {t("updates.notes")}
            </button>
          )}
          {!locked() && <button onClick={() => void act(updatesApi.dismiss)}>{t("updates.later")}</button>}
        </div>
      </Dialog>
    </Show>
  );
}
