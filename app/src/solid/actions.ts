import { createSignal, onCleanup, type Accessor } from "solid-js";
import { ask } from "@tauri-apps/plugin-dialog";
import { errorMessage } from "../errors";
import { t } from "./i18n";

export function createAction(fail: (error: unknown) => void) {
  let alive = true;
  let active = false;
  const [busy, setBusy] = createSignal(false);
  onCleanup(() => { alive = false; });
  async function act<T>(call: () => Promise<T>, done?: (result: T) => void) {
    if (active || !alive) return;
    active = true;
    setBusy(true);
    try {
      const result = await call();
      if (alive) done?.(result);
    } catch (error) {
      if (alive) fail(error);
    } finally {
      active = false;
      if (alive) setBusy(false);
    }
  }
  return { busy, act };
}

export function createFormGuard(dirty: Accessor<boolean>, close: () => void) {
  const [error, setError] = createSignal<string | null>(null);
  const [confirming, setConfirming] = createSignal(false);
  const { busy: locked, act } = createAction(e => setError(errorMessage(t, e)));
  function save<T>(action: () => Promise<T>, onSaved: (result: T) => void) {
    return act(() => {
      setError(null);
      setConfirming(false);
      return action();
    }, onSaved);
  }
  function requestClose() {
    return act(async () => {
      setConfirming(true);
      return !dirty() || ask(t("editor.discardMessage"), {
        title: t("editor.discardTitle"), kind: "warning", okLabel: t("work.discard"), cancelLabel: t("work.keepEditing"),
      });
    }, confirmed => { if (confirmed) close(); });
  }
  return { busy: () => locked() && !confirming(), locked, error, save, requestClose };
}
