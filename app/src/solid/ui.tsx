import { omit, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { t } from "./i18n";
import type { Translate } from "../state";

const paths = {
  task: "M5 3h10v14H5z M8 7h4 M8 10h4 M8 13h2",
  close: "M5 5l10 10 M15 5L5 15",
  attach: "M7 10l5-5a3 3 0 014 4l-7 7a4 4 0 01-6-6l7-7 M6 11l6-6",
  bot: "M4 7h12v9H4z M10 3v4 M7 11h.01 M13 11h.01 M7 14h6",
  workflow: "M3 3h5v5H3z M12 12h5v5h-5z M8 5h6v7 M5 8v6h7",
  play: "M6 4l10 6-10 6z",
  pause: "M6 4v12 M14 4v12",
  stop: "M5 5h10v10H5z",
  more: "M4 10h.01 M10 10h.01 M16 10h.01",
  dependency: "M3 5h5v5H3z M12 10h5v5h-5z M8 7h7v3",
  plus: "M10 4v12 M4 10h12",
  board: "M3 3h4v14H3z M8 3h4v9H8z M13 3h4v12h-4z",
  overview: "M3 3h6v6H3z M12 3h5v4h-5z M3 12h6v5H3z M12 10h5v7h-5z",
  schedule: "M16 6a7 7 0 10.5 7 M16 2v4h-4 M10 6v4l3 2",
  archive: "M3 3h14v4H3z M4 7v10h12V7 M8 10h4",
  settings: "M3 5h14 M3 15h14 M7 3v4 M13 13v4 M3 10h14 M12 8v4",
  folder: "M2 5h6l2 2h8v10H2z",
  back: "M12 4l-6 6 6 6",
  forward: "M8 4l6 6-6 6",
  reload: "M16 6a7 7 0 10.5 7 M16 2v4h-4",
  external: "M11 3h6v6 M17 3l-9 9 M8 4H3v13h13v-5",
  target: "M10 1v4 M10 15v4 M1 10h4 M15 10h4 M10 5a5 5 0 100 10 5 5 0 000-10",
  skill: "M10 2l2.5 5.5L18 10l-5.5 2.5L10 18l-2.5-5.5L2 10l5.5-2.5z",
  person: "M10 3a3.5 3.5 0 100 7 3.5 3.5 0 000-7 M3.5 17.5a6.5 6.5 0 0113 0",
  review: "M8.5 3a5.5 5.5 0 100 11 5.5 5.5 0 000-11 M12.5 12.5L17 17",
} as const;

export type IconName = keyof typeof paths;
export function Icon(props: { name: IconName }) {
  return <svg class="ui-icon" width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={paths[props.name]} /></svg>;
}

/** Stands in for what is not the app's own text in a translated sentence while the sentence is split; no translation
 * holds it. */
const SLOT = "\u0000";

/** The sentence `key` with `node` in place of its `{{name}}`. The sentence around it is the app's own, split at the slot,
 * so nothing in `node` can add to it or read as part of it. */
export function withNode(t: Translate, key: string, name: string, node: JSX.Element, params: Record<string, string | number> = {}) {
  const [before, after = ""] = t(key, { ...params, [name]: SLOT }).split(SLOT);
  return <>{before}{node}{after}</>;
}

/** The sentence `key` with the bot's `texts` in place of its `{{name}}`, each in a code element, which marks it as the
 * bot's and keeps its characters as they are (`withNode`). */
export function withCode(t: Translate, key: string, name: string, texts: string[]) {
  return withNode(t, key, name, texts.map((text, i) => <>{i > 0 && ", "}<code>{text}</code></>));
}

type ButtonProps = JSX.ButtonHTMLAttributes<HTMLButtonElement>;
type Content = { children: JSX.Element };

export function Button(props: ButtonProps & { variant?: "primary" | "secondary" | "ghost" | "danger" }) {
  return <button type="button" {...omit(props, "variant", "class")}
    class={`ui-button ${props.variant ?? "secondary"} ${props.class ?? ""}`.trim()} />;
}

export function PageHeader(props: { title: string; description?: string; actions?: JSX.Element }) {
  return <header class="page-header"><div class="page-heading"><h1>{props.title}</h1>
    {props.description && <p class="muted">{props.description}</p>}</div>
    {props.actions && <div class="header-actions">{props.actions}</div>}</header>;
}

export function EditorSection(props: Content & { title: string }) {
  return <section class="editor-section"><h2>{props.title}</h2><div class="editor-section-content">{props.children}</div></section>;
}

export function Field(props: Content & { label: string; hint?: string; error?: JSX.Element; class?: string }) {
  return <label class={`form-field ${props.class ?? ""}`.trim()}><span class="field-label">{props.label}</span>
    {props.children}{props.hint && <span class="field-hint muted">{props.hint}</span>}{props.error}</label>;
}

export function StatusBadge(props: Content) {
  return <span class="badge">{props.children}</span>;
}

export function ActionMenu(props: Content & { label: string }) {
  let menu!: HTMLDetailsElement;
  function close() {
    menu.open = false;
    menu.querySelector("summary")?.focus();
  }
  return <details ref={menu} class="action-menu" onFocusOut={event => {
    if (!menu.contains(event.relatedTarget as Node | null)) menu.open = false;
  }} onKeyDown={event => {
    if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); close(); }
  }}>
    <summary aria-label={props.label} title={props.label}><Icon name="more" /></summary>
    <div class="action-menu-items" onClick={event => {
      if ((event.target as HTMLElement).closest("button")) close();
    }}>{props.children}</div>
  </details>;
}

export function PropertyButton(props: ButtonProps & { icon: IconName }) {
  return <button type="button" {...omit(props, "icon", "children")} class="property-control"><Icon name={props.icon} />{props.children}</button>;
}

interface DialogProps extends Content {
  labelledBy: string;
  onRequestClose: () => void;
  class?: string;
  initialFocus?: () => HTMLElement | undefined;
  dialogRef?: (dialog: HTMLDialogElement) => void;
  onKeyDown?: (event: KeyboardEvent) => void;
  submitOnShortcut?: boolean;
}

export function Dialog(props: DialogProps) {
  let dialog!: HTMLDialogElement;
  onSettled(() => {
    const previous = document.activeElement;
    dialog.showModal();
    (props.initialFocus?.() ?? dialog.querySelector<HTMLElement>("[data-autofocus]") ??
      dialog.querySelector<HTMLElement>("button:not(:disabled)"))?.focus();
    return () => {
      dialog.close();
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus();
    };
  });
  function keys(event: KeyboardEvent) {
    props.onKeyDown?.(event);
    if (!event.defaultPrevented && props.submitOnShortcut && event.key === "Enter" &&
        (event.metaKey || event.ctrlKey) && !event.isComposing) {
      event.preventDefault();
      dialog.querySelector("form")?.requestSubmit();
    }
  }
  return <dialog ref={el => { dialog = el; props.dialogRef?.(el); }} class={`ui-dialog ${props.class ?? ""}`.trim()}
    aria-labelledby={props.labelledBy} onKeyDown={keys}
    onCancel={event => { event.preventDefault(); props.onRequestClose(); }}>{props.children}</dialog>;
}

export function DialogHeader(props: { id: string; title: string; icon: IconName; onClose: () => void; locked?: boolean }) {
  return <header class="dialog-header"><div class="dialog-heading"><Icon name={props.icon} /><h2 id={props.id}>{props.title}</h2></div>
    <Button variant="ghost" class="icon-button" disabled={props.locked} aria-label={t("board.close")}
      title={t("board.close")} onClick={() => props.onClose()}><Icon name="close" /></Button>
  </header>;
}
