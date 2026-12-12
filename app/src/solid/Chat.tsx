import { createEffect, createMemo, For } from "solid-js";
import { createSignal } from "solid-js";
import { t } from "./i18n";
import { useProjectApi } from "./context";

import { ask } from "@tauri-apps/plugin-dialog";
import { USER, type BotView, type Message, type SessionView } from "../api";
import { avatarTextColor } from "../colors";
import type { Draft } from "../drafts";
import type { Proposal } from "../proposals";
import { confirmRemoval } from "../removal";
import AttentionCard from "./AttentionCard";
import Composer from "./Composer";
import MessageItem, { senderName } from "./MessageItem";
import PanelGlyph from "./PanelGlyph";
import SessionName, { SessionNameInput } from "./SessionName";
import type { RenderChatLayout } from "./ChatLayout";
import TerminalView from "./TerminalView";
import { ActionMenu, Icon } from "./ui";

interface Props {
  bot: BotView;
  session: SessionView | null;
  label: string | null;
  cascade: number;
  onSent: (session: SessionView) => void;
  onRemoved: (ids: string[]) => void;
  onArchive: () => Promise<void>;
  focusComposer: boolean;
  messages: Message[];
  onError: (error: unknown) => void;
  onEdit: () => void;
  draft: Draft;
  onDraftChange: (update: (draft: Draft) => Draft) => void;
  browserOpen: boolean;
  onToggleBrowser: () => void;
  onBack?: () => void;
  renderLayout?: RenderChatLayout;
  /** Opens the task form filled in with a task the bot suggested in this chat. */
  onProposal?: (proposal: Proposal) => void;
}

export default function Chat(props: Props) {
  const api = useProjectApi();

  const browserLabel = () => (props.browserOpen ? t("browser.hide") : t("browser.show"));
  let messagesRef!: HTMLDivElement;
  const [terminalOpen, setTerminalOpen] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [renaming, setRenaming] = createSignal(false);
  const status = () => props.session?.status ?? "offline";
  const panelOpen = () => props.session !== null && terminalOpen() && status() !== "needs_attention";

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

  async function close() {
    if (!props.session) return;
    const confirmed = await ask(t("chat.closeSessionConfirm", { name: props.label ?? t("chat.newSession") }), {
      title: t("chat.closeSession"),
      kind: "warning",
      okLabel: t("chat.closeSession"),
      cancelLabel: t("createBot.cancel"),
    }).catch((e: unknown) => {
      props.onError(e);
      return false;
    });
    if (confirmed) await act(() => api.stopSession(props.session!.id));
  }

  async function remove() {
    if (!props.session) return;
    const confirmed = await confirmRemoval(t, props.label ?? t("chat.newSession"), props.cascade).catch(
      (e: unknown) => {
        props.onError(e);
        return false;
      },
    );
    if (confirmed) await act(async () => props.onRemoved(await api.removeSession(props.session!.id)));
  }

  const metadata = (
    <div class="muted">
      {props.renderLayout && <>{props.label ?? t("chat.newSession")} · </>}@{props.bot.handle} ·{" "}
      {t(`providers.${props.bot.provider}`)}
      {props.session && (
        <>
          {" "}
          · <span class={`status-text ${status()}`}>{t(`status.${status()}`)}</span>
        </>
      )}
      {renaming() && props.session && (
        <SessionNameInput
          session={props.session}
          label={props.label ?? t("chat.newSession")}
          onDone={() => setRenaming(false)}
          onError={props.onError}
        />
      )}
    </div>
  );

  const actions = (
    <div class="header-actions">
      {props.onBack && (
        <button class="link-button" onClick={props.onBack}>
          {t("board.back")}
        </button>
      )}
      {props.session && status() === "working" && (
        <button class="ui-button" onClick={() => void api.stopTurn(props.session!.id).catch(props.onError)}>
          <Icon name="stop" />
          {t("chat.stop")}
        </button>
      )}
      {props.session && status() !== "needs_attention" && (
        <button onClick={() => setTerminalOpen(!panelOpen())}>
          {panelOpen() ? t("terminal.hide") : t("terminal.show")}
        </button>
      )}
      <ActionMenu label={t("chat.actions")}>
        {props.renderLayout && props.session && <button onClick={() => setRenaming(true)}>{t("chat.rename")}</button>}
        {props.session && status() !== "offline" && (
          <button disabled={busy()} onClick={() => void close()}>
            {t("chat.closeSession")}
          </button>
        )}
        {props.session && (
          <button disabled={busy()} title={t("chat.archiveSessionHint")} onClick={() => void act(props.onArchive)}>
            {t("chat.archiveSession")}
          </button>
        )}
        {props.session && (
          <button class="danger" disabled={busy()} onClick={() => void remove()}>
            {t("chat.removeSession")}
          </button>
        )}
        <button onClick={() => void api.openBotFolder(props.bot.id).catch(props.onError)}>
          {t("chat.showFolder")}
        </button>
        <button onClick={props.onEdit}>{t("chat.edit")}</button>
      </ActionMenu>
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
          <span class="avatar" style={{ background: props.bot.color, color: avatarTextColor(props.bot.color) }}>
            {props.bot.display_name.slice(0, 1).toUpperCase()}
          </span>
          <div class="chat-heading">
            <div class="chat-title" title={`${props.bot.display_name} · ${props.label ?? t("chat.newSession")}`}>
              {props.bot.display_name}{" "}
              <span class="chat-session">
                ·{" "}
                {props.session && props.label ? (
                  <SessionName session={props.session} label={props.label} onError={props.onError} />
                ) : (
                  (props.label ?? t("chat.newSession"))
                )}
              </span>
            </div>
            {metadata}
          </div>
          {actions}
        </header>
      )}
      <div ref={messagesRef} class="messages">
        {props.messages.length === 0 && <p class="muted empty">{t("chat.empty", { name: props.bot.display_name })}</p>}
        <For each={props.messages}>
          {(m) => (
            <MessageItem
              message={m}
              mine={m.sender === USER}
              senderName={senderName(m, props.bot.display_name, t)}
              senderHandle={m.sender === props.bot.id ? props.bot.handle : undefined}
              onError={props.onError}
              onProposal={m.system_code === "delivery_proposal" ? props.onProposal : undefined}
            />
          )}
        </For>
      </div>
      {props.session && status() === "needs_attention" && (
        <AttentionCard session={props.session} onError={props.onError} />
      )}
      {panelOpen() && (
        <section class="terminal-panel">
          <TerminalView sessionId={props.session!.id} />
          <div class="actions">
            <button disabled={busy()} onClick={() => void act(() => api.restartSession(props.session!.id))}>
              {t("attention.restart")}
            </button>
            <button onClick={() => setTerminalOpen(false)}>{t("terminal.close")}</button>
          </div>
        </section>
      )}
      <Composer
        bot={props.bot}
        sessionId={props.session?.id ?? null}
        onSent={props.onSent}
        autoFocus={props.focusComposer}
        draft={props.draft}
        onDraftChange={props.onDraftChange}
        onError={props.onError}
        options={props.session?.waiting_options ?? []}
      />
    </section>
  );

  return props.renderLayout ? props.renderLayout({ metadata, actions, content }) : content;
}
