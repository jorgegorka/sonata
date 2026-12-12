import { createEffect, createMemo, createSignal, onSettled, type Accessor } from "solid-js";
import { api, type BrowserPick, type PageState } from "../api";
import { browserReducer, initialBrowser, panelStorage, writeWidth, type BrowserAction } from "../browser";
import { pickBody, pickStrings, pickTarget } from "../pick";
import type { Selection } from "../selection";
import type { ProjectStore } from "./stores";
import { subscribe } from "./resources";
import { language, t } from "./i18n";

export function createBrowserController(
  selected: Accessor<ProjectStore | null>,
  route: Accessor<Selection | null>,
  blocked: Accessor<boolean>,
  fail: (e: unknown) => void,
  archiving: Accessor<string | null> = () => null,
) {
  const [state, set] = createSignal(initialBrowser(panelStorage()));
  const dispatch = (action: BrowserAction) => set((previous) => browserReducer(previous, action));
  const shown = createMemo(() => state().open && !!route() && !blocked());
  const target = createMemo(() => {
    const project = selected();
    const chat = route();
    return project && chat && pickTarget(chat, project.sessions.list(), project.bots.list(), archiving(), t);
  });
  const label = createMemo(() => (target() ? t("pick.to", { target: target()!.label }) : null));
  let pending = false;
  const pick = (on: boolean) => {
    void (on ? api.browserPickStart(pickStrings(t), label()) : api.browserPickStop()).catch(fail);
  };
  function togglePick() {
    if (state().picking) return pick(false);
    if (!target() || !state().url) return;
    if (state().open) return pick(true);
    pending = true;
    dispatch({ type: "toggle" });
  }
  async function sendPick(selection: BrowserPick) {
    const project = selected();
    const to = target();
    let ok = false;
    try {
      if (!project || !to) throw Error(t("browser.pickNoChat"));
      const sent = await project.api.sendMessage(to.botId, to.sessionId, pickBody(selection));
      project.receive({ type: "session_added", session: sent.session, project_id: project.id });
      ok = true;
    } catch (error) {
      fail(error);
    } finally {
      void api.browserPickResult(ok).catch(fail);
    }
  }
  const page = (page: PageState) => dispatch({ type: "page", page });
  const toggle = () => dispatch({ type: "toggle" });
  const close = () => dispatch({ type: "close" });
  createEffect(shown, (visible) => {
    if (visible) return;
    void api.browserClose().catch(fail);
    dispatch({ type: "hide" });
  });
  createEffect(
    createMemo(() => state().open),
    (open) => {
      if (!open) pending = false;
      void api.setBrowserShown(open).catch(fail);
    },
  );
  createEffect(
    createMemo(() => state().width),
    (width) => writeWidth(panelStorage(), width),
  );
  createEffect(label, (value) => {
    void api.browserPickTarget(value).catch(fail);
  });
  createEffect(language, () => {
    if (state().picking) pick(true);
  });
  createEffect(selected, () => {
    close();
    pick(false);
  });
  onSettled(() => {
    const stops = [
      subscribe<void>(api.onToggleBrowser, toggle, fail),
      subscribe(api.onBrowserState, page, fail),
      subscribe(api.onBrowserPick, (event) => void sendPick(event), fail),
      subscribe(api.onBrowserPickMode, (on) => dispatch({ type: "picking", on }), fail),
      subscribe<void>(api.onTogglePick, togglePick, fail),
      subscribe<void>(api.onBrowserPickRefused, () => fail(Error(t("browser.pickRefused"))), fail),
    ];
    return () => {
      for (const stop of stops) stop();
      void api.browserClose().catch(fail);
    };
  });
  return {
    state,
    shown,
    target,
    page,
    pick,
    close,
    open(url?: string) {
      if (url) dispatch({ type: "open", url });
      else if (!route() && state().open) return;
      else toggle();
    },
    ready() {
      if (pending) {
        pending = false;
        pick(true);
      }
    },
    stalled: () => dispatch({ type: "stalled" }),
    resize: (width: number) => dispatch({ type: "resize", width, windowWidth: window.innerWidth }),
  };
}
