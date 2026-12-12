import { createEffect, createMemo, For } from "solid-js";
import { t } from "./i18n";
import type { BotView, Message, SessionView, ThreadSummary } from "../api";
import { threadName } from "../state";
import MessageItem from "./MessageItem";
import PanelGlyph from "./PanelGlyph";
import type { RenderChatLayout } from "./ChatLayout";

interface Props {
  thread: ThreadSummary;
  bots: BotView[];
  sessions: SessionView[];
  messages: Message[];
  onError: (error: unknown) => void;
  browserOpen: boolean;
  onToggleBrowser: () => void;
  onBackToArchive?: () => void;
  onBack?: () => void;
  readOnly?: boolean;
  renderLayout?: RenderChatLayout;
}

export default function ThreadView(props: Props) {
  const browserLabel = () => (props.browserOpen ? t("browser.hide") : t("browser.show"));
  let messagesRef!: HTMLDivElement;

  createEffect(
    createMemo(() => props.messages.length),
    () => {
      messagesRef.scrollTop = messagesRef.scrollHeight;
    },
  );

  const nameOf = (id: string) => props.bots.find((b) => b.id === id)?.display_name ?? t("thread.deletedBot");
  const metadata = (
    <div>
      <div class="chat-title">{threadName(props.thread, props.sessions, props.bots, t)}</div>
      <div class="muted">
        {t((props.readOnly ?? props.onBackToArchive !== undefined) ? "thread.archived" : "thread.readOnly")}
      </div>
    </div>
  );

  const actions = (
    <div class="header-actions">
      {props.onBack && (
        <button class="link-button" onClick={props.onBack}>
          {t("board.back")}
        </button>
      )}
      {props.onBackToArchive && (
        <button class="link-button" onClick={props.onBackToArchive}>
          ← {t("archive.title")}
        </button>
      )}
      <button
        class="icon-button panel-toggle"
        onClick={props.onToggleBrowser}
        aria-label={browserLabel()}
        title={browserLabel()}
      >
        <PanelGlyph side="right" />
      </button>
    </div>
  );

  const content = (
    <section class="chat">
      {!props.renderLayout && (
        <header class="chat-header">
          {metadata}
          {actions}
        </header>
      )}
      <div ref={messagesRef} class="messages">
        {props.messages.length === 0 && <p class="muted empty">{t("thread.empty")}</p>}
        <For each={props.messages}>
          {(m) => (
            <MessageItem
              message={m}
              mine={false}
              senderName={nameOf(m.sender)}
              onError={props.onError}
              readOnly={props.readOnly ?? props.onBackToArchive !== undefined}
            />
          )}
        </For>
      </div>
    </section>
  );

  return props.renderLayout ? props.renderLayout({ metadata, actions, content }) : content;
}
