import { createSignal, onSettled } from "solid-js";
import { t } from "./i18n";
import { Icon } from "./ui";
import { useProjectApi } from "./context";

import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { answerBody } from "../answer";
import { type BotView, type SessionView } from "../api";
import { EMPTY_DRAFT, type Draft } from "../drafts";
import { addFiles, fileName } from "../files";

interface Props {
  bot: BotView;
  sessionId: string | null;
  onSent: (session: SessionView) => void;
  autoFocus: boolean;
  draft: Draft;
  onDraftChange: (update: (draft: Draft) => Draft) => void;
  onError: (error: unknown) => void;
  options: string[];
  send?: (body: string, files: string[]) => Promise<SessionView>;
  placeholder?: string;
}

export default function Composer(props: Props) {
  const api = useProjectApi();

  const [dragging, setDragging] = createSignal(false);
  const [sending, setSending] = createSignal(false);
  let inFlight = 0;
  let box!: HTMLTextAreaElement;

  onSettled(() => {
    if (props.autoFocus) box.focus();
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (cancelled) return;
        const drag = event.payload;
        if (drag.type === "drop") {
          setDragging(false);
          props.onDraftChange((d) => ({ ...d, files: addFiles(d.files, drag.paths) }));
        } else {
          setDragging(drag.type !== "leave");
        }
      })
      .then((u) => {
        if (cancelled) u();
        else unlisten = u;
      })
      .catch(error => { if (!cancelled) props.onError(error); });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  });

  async function pickFiles() {
    const attach = props.onDraftChange;
    try {
      const picked = await open({ multiple: true, directory: false });
      if (picked) attach((d) => ({ ...d, files: addFiles(d.files, Array.isArray(picked) ? picked : [picked]) }));
    } catch (e) {
      props.onError(e);
    }
  }

  async function send(option?: string) {
    if (option !== undefined && inFlight) return;
    const body = option === undefined ? props.draft.text.trim() : answerBody(option, props.draft.text);
    if (!body && props.draft.files.length === 0) return;
    const unsent = { text: props.draft.text, files: [...props.draft.files] };
    const restore = props.onDraftChange;
    ++inFlight;
    setSending(true);
    props.onDraftChange(() => EMPTY_DRAFT);
    try {
      if (props.send) {
        props.onSent(await props.send(body, unsent.files));
      } else {
        const sent = await api.sendMessage(props.bot.id, props.sessionId, body, unsent.files);
        if (props.sessionId === null) props.onSent(sent.session);
      }
    } catch (e) {
      restore((current) => (current.text === "" && current.files.length === 0 ? unsent : current));
      props.onError(e);
    } finally {
      setSending(--inFlight > 0);
    }
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void send();
    }
  }

  const placeholder = () => props.placeholder ?? t("chat.placeholder", { name: props.bot.display_name });
  return (
    <footer class={dragging() ? "composer dragging" : "composer"}>
      {props.options.length > 0 && (
        <div class="answer-options">
          {props.options.map((option) => (
            <button disabled={sending()} onClick={() => void send(option)}>
              {props.draft.text.trim() ? t("chat.optionWithComment", { option }) : option}
            </button>
          ))}
        </div>
      )}
      {props.draft.files.length > 0 && (
        <ul class="pending-files">
          {props.draft.files.map((f) => (
            <li class="chip">
              <Icon name="attach" />
              <span class="chip-label">{fileName(f)}</span>
              <button
                class="icon-button"
                aria-label={t("chat.removeFile", { name: fileName(f) })}
                onClick={() => props.onDraftChange((d) => ({ ...d, files: d.files.filter((x) => x !== f) }))}
              >
                <Icon name="close" />
              </button>
            </li>
          ))}
        </ul>
      )}
      <textarea
        value={props.draft.text}
        onInput={(e) => {
          const text = e.currentTarget.value;
          props.onDraftChange((d) => ({ ...d, text }));
        }}
        onKeyDown={onKeyDown}
        placeholder={placeholder()}
        aria-label={placeholder()}
        ref={box}
        rows={3}
      />

      <div class="composer-row">
        <span class="muted">{dragging() ? t("chat.dropHere") : t("chat.hint")}</span>
        <div class="actions">
          <button
            class="icon-button ghost"
            onClick={() => void pickFiles()}
            aria-label={t("chat.attach")}
            title={t("chat.attach")}
          >
            <Icon name="attach" />
          </button>
          <button
            class="primary"
            onClick={() => void send()}
            disabled={!props.draft.text.trim() && props.draft.files.length === 0}
          >
            {t("chat.send")}
          </button>
        </div>
      </div>
    </footer>
  );
}
