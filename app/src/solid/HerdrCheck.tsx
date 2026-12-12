import { createSignal, createEffect } from "solid-js";
import { t } from "./i18n";
import { api, type HerdrStatus } from "../api";

export default function HerdrCheck(props: { onError: (error: unknown) => void }) {
  const [status, setStatus] = createSignal<HerdrStatus | null>(null);

  createEffect(
    () => props.onError,
    () => {
      let cancelled = false;
      api
        .herdrStatus()
        .then((s) => {
          if (!cancelled) setStatus(s);
        })
        .catch(props.onError);
      return () => {
        cancelled = true;
      };
    },
  );

  return (
    <div class={`check-row ${status()?.error ? "missing" : status() ? "ready" : ""}`}>
      <strong>{t("tools.herdr")}</strong>
      {status() === null ? (
        <span class="muted">{t("tools.checking")}</span>
      ) : status()!.error ? (
        <span class="error-text">{t("tools.herdrFailed", { error: status()!.error })}</span>
      ) : (
        <span>{t("tools.herdrReady", { version: status()!.version, protocol: status()!.protocol })}</span>
      )}
    </div>
  );
}
