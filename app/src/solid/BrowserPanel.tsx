import { createSignal, createEffect, createMemo, onSettled } from "solid-js";
import { t } from "./i18n";
import { Icon, type IconName } from "./ui";
import { useProjectApi } from "./context";

import { openUrl } from "@tauri-apps/plugin-opener";
import { type PageState, type Placement } from "../api";
import { dragWidth, panelTitle, pickButton, placement, samePlacement, type BrowserState } from "../browser";

const viewport = () => ({ width: window.innerWidth, height: window.innerHeight });
const LOAD_TIMEOUT_MS = 30_000;

interface Props {
  state: BrowserState;
  onPage: (page: PageState) => void;
  onClose: () => void;
  onStalled: () => void;
  onResize: (width: number) => void;
  onError: (error: unknown) => void;
  picking: boolean;
  pickAvailable: boolean;
  onPick: (on: boolean) => void;
  onShown: () => void;
}

export default function BrowserPanel(props: Props) {
  const api = useProjectApi();

  let placeholder!: HTMLDivElement;
  let aside!: HTMLElement;
  let drag: { pointerId: number; startX: number; startWidth: number } | null = null;
  const [draft, setDraft] = createSignal<string | null>(null);
  const request = createMemo(() => props.state.request);
  createEffect(request, (next) => {
    let alive = true;
    const rect = placement(placeholder.getBoundingClientRect(), viewport());
    const opened = next ? api.browserOpen(next.url, rect) : api.browserShow(rect);
    void opened
      .then((page) => {
        if (!alive || !page) return;
        props.onPage(page);
        props.onShown();
      })
      .catch((error) => {
        if (!alive) return;
        if (next) props.onClose();
        props.onError(error);
      });
    return () => {
      alive = false;
    };
  });

  const loadingUrl = createMemo(() => (props.state.loading ? props.state.url : null));
  createEffect(loadingUrl, (url) => {
    if (url === null) return;
    const timer = setTimeout(props.onStalled, LOAD_TIMEOUT_MS);
    return () => clearTimeout(timer);
  });

  onSettled(() => {
    const el = placeholder;
    let last: Placement | null = null;
    const place = () => {
      const next = placement(el.getBoundingClientRect(), viewport());
      if (last && samePlacement(last, next)) return;
      last = next;
      api.browserPlace(next).catch(props.onError);
    };
    const observer = new ResizeObserver(place);
    observer.observe(el);
    window.addEventListener("resize", place);
    return () => {
      observer.disconnect();
      if (drag) document.body.classList.remove("resizing");
      window.removeEventListener("resize", place);
    };
  });

  function onAddressKey(e: KeyboardEvent & { currentTarget: HTMLInputElement }) {
    if (e.key === "Enter" && !e.isComposing) {
      const address = draft() ?? props.state.url;
      const el = placeholder;
      setDraft(null);
      if (!el) return;
      const rect = placement(el.getBoundingClientRect(), viewport());
      api.browserNavigate(address, rect).catch(props.onError);
    } else if (e.key === "Escape") {
      setDraft(null);
      e.currentTarget.blur();
    }
  }

  function onDividerDown(e: PointerEvent & { currentTarget: HTMLDivElement }) {
    if (e.button !== 0 || !aside) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag = { pointerId: e.pointerId, startX: e.clientX, startWidth: aside.getBoundingClientRect().width };
    document.body.classList.add("resizing");
  }
  function onDividerMove(e: PointerEvent & { currentTarget: HTMLDivElement }) {
    const d = drag;
    if (d && d.pointerId === e.pointerId) props.onResize(dragWidth(d.startWidth, d.startX, e.clientX));
  }
  function onDividerUp(e: PointerEvent & { currentTarget: HTMLDivElement }) {
    if (!drag) return;
    e.currentTarget.releasePointerCapture(e.pointerId);
    drag = null;
    document.body.classList.remove("resizing");
  }

  const iconButton = (key: string, glyph: IconName, onClick: () => void, disabled = () => false) => (
    <button class="icon-button" aria-label={t(key)} title={t(key)} onClick={onClick} disabled={disabled()}>
      <Icon name={glyph} />
    </button>
  );

  const pick = () => pickButton({ picking: props.picking, url: props.state.url, pickAvailable: props.pickAvailable });

  return (
    <aside ref={aside} class="browser-panel" aria-busy={props.state.loading ? "true" : "false"}>
      <div
        class="browser-divider"
        onPointerDown={onDividerDown}
        onPointerMove={onDividerMove}
        onPointerUp={onDividerUp}
        onPointerCancel={onDividerUp}
      />

      <div class="browser-body">
        <header class="browser-header">
          <strong class="browser-title">{panelTitle(props.state) ?? t("browser.title")}</strong>
          {iconButton("browser.close", "close", props.onClose)}
        </header>
        <div class="browser-toolbar">
          {iconButton(
            "browser.back",
            "back",
            () => void api.browserBack().catch(props.onError),
            () => !props.state.url,
          )}
          {iconButton(
            "browser.forward",
            "forward",
            () => void api.browserForward().catch(props.onError),
            () => !props.state.url,
          )}
          {iconButton(
            "browser.reload",
            "reload",
            () => void api.browserReload().catch(props.onError),
            () => !props.state.url,
          )}
          <button
            class={props.picking ? "icon-button active" : "icon-button"}
            aria-pressed={props.picking ? "true" : "false"}
            aria-label={t(pick().label)}
            title={t(pick().label)}
            onClick={() => props.onPick(!props.picking)}
            disabled={pick().disabled}
          >
            <Icon name="target" />
          </button>
          <input
            type="text"
            aria-label={t("browser.address")}
            placeholder={t("browser.address")}
            value={draft() ?? props.state.url}
            spellcheck="false"
            onInput={(e) => setDraft(e.currentTarget.value)}
            onFocus={(e) => e.currentTarget.select()}
            onBlur={() => setDraft(null)}
            onKeyDown={onAddressKey}
          />

          {iconButton(
            "browser.openInBrowser",
            "external",
            () => void openUrl(props.state.url).catch(props.onError),
            () => !props.state.url,
          )}
          {props.state.loading && <div class="browser-progress" />}
        </div>
        {props.state.stalled && <p class="browser-note muted">{t("browser.stalled")}</p>}
        <div ref={placeholder} class="browser-page" />
      </div>
    </aside>
  );
}
