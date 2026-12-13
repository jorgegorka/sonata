import { createEffect, createMemo, For } from "solid-js";
import { createSignal } from "solid-js";
import i18n, { t } from "./i18n";
import { useProjectApi } from "./context";

import { USER, type BotView, type Message, type SessionView } from "../api";
import { archivedDate } from "../archive";
import { avatarTextColor } from "../colors";
import { confirmRemoval } from "../removal";
import MessageItem, { senderName } from "./MessageItem";
import PanelGlyph from "./PanelGlyph";
import SessionName from "./SessionName";

interface Props {
  bot: BotView;
  session: SessionView;
  label: string;
  cascade: number;
  messages: Message[];
  onRemoved: (ids: string[]) => void;
  onBack: () => void;
  onError: (error: unknown) => void;
  browserOpen: boolean;
  onToggleBrowser: () => void;
  embedded?: boolean;
}

export default function ArchivedSessionView(props: Props) {
  const api = useProjectApi();

  const browserLabel = () => (props.browserOpen ? t("browser.hide") : t("browser.show"));
  let messagesRef!: HTMLDivElement;
  const [busy, setBusy] = createSignal(false);

  createEffect(
    createMemo(() => props.messages.length),
    () => {
      messagesRef.scrollTop = messagesRef.scrollHeight;
    },
  );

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

  async function remove() {
    const confirmed = await confirmRemoval(t, props.label, props.cascade).catch((e: unknown) => {
      props.onError(e);
      return false;
    });
    if (confirmed) await act(async () => props.onRemoved(await api.removeSession(props.session!.id)));
  }

  return (
    <section class="chat">
      {!(props.embedded ?? false) && (
        <header class="chat-header">
          <span class="avatar" style={{ background: props.bot.color, color: avatarTextColor(props.bot.color) }}>
            {props.bot.display_name.slice(0, 1).toUpperCase()}
          </span>
          <div class="chat-heading">
            <div class="chat-title" title={`${props.bot.display_name} · ${props.label}`}>
              {props.bot.display_name}{" "}
              <span class="chat-session">
                · <SessionName session={props.session} label={props.label} onError={props.onError} />
              </span>
            </div>
            <div class="muted">
              {t("archive.archivedOn", { date: archivedDate(props.session, i18n.language) })} · {t("archive.readOnly")}
            </div>
          </div>
          <div class="header-actions">
            <button class="link-button" onClick={props.onBack}>
              ← {t("archive.title")}
            </button>
            <button
              class="primary"
              disabled={busy()}
              onClick={() => void act(async () => void (await api.restoreSession(props.session!.id)))}
            >
              {t("archive.restore")}
            </button>
            <button class="danger" disabled={busy()} onClick={() => void remove()}>
              {t("chat.removeSession")}
            </button>
            <button onClick={() => void api.openBotFolder(props.bot.id).catch(props.onError)}>
              {t("chat.showFolder")}
            </button>
            <button
              class="icon-button panel-toggle"
              onClick={props.onToggleBrowser}
              aria-label={browserLabel()}
              title={browserLabel()}
            >
              <PanelGlyph side="right" />
            </button>
          </div>
        </header>
      )}
      <div ref={messagesRef} class="messages">
        {(props.embedded ?? false) && <p class="muted">{t("archive.readOnly")}</p>}
        {props.messages.length === 0 && <p class="muted empty">{t("thread.empty")}</p>}
        <For each={props.messages}>
          {(m) => (
            <MessageItem
              message={m}
              mine={m.sender === USER}
              senderName={senderName(m, props.bot.display_name, t)}
              senderHandle={m.sender === props.bot.id ? props.bot.handle : undefined}
              onError={props.onError}
              readOnly
            />
          )}
        </For>
      </div>
    </section>
  );
}
