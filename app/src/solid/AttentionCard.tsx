import { createSignal } from "solid-js";
import { t } from "./i18n";
import { useProjectApi } from "./context";

import { type SessionView } from "../api";
import TerminalView from "./TerminalView";

interface Props {
  session: SessionView;
  onError: (error: unknown) => void;
}

export default function AttentionCard(props: Props) {
  const api = useProjectApi();

  const [running, setRunning] = createSignal<boolean | null>(null);
  const [busy, setBusy] = createSignal(false);

  async function act(action: () => Promise<void>) {
    setBusy(true);
    try {
      await action();
    } catch (e) {
      props.onError(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="attention" role="alert">
      <strong>{t("attention.title")}</strong>
      <span class="muted">{running() === false ? t("attention.notRunning") : t("attention.dialog")}</span>
      <TerminalView sessionId={props.session.id} onRunning={setRunning} noteWhenStopped={false} />
      <div class="actions">
        {running() !== false && (
          <button disabled={busy()} onClick={() => void act(() => api.answerDialog(props.session.id, "continue"))}>
            {t("attention.continue")}
          </button>
        )}
        {running() !== false && (
          <button disabled={busy()} onClick={() => void act(() => api.answerDialog(props.session.id, "cancel"))}>
            {t("attention.cancel")}
          </button>
        )}
        <button class="primary" disabled={busy()} onClick={() => void act(() => api.restartSession(props.session.id))}>
          {t("attention.restart")}
        </button>
      </div>
    </div>
  );
}
