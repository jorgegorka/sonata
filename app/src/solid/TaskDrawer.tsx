import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isUnread, trailOf, trailView, type BoardTask } from "../board";
import { avatarTextColor } from "../colors";
import { drawerAfter, fullChatOf, handoffsOf, openTask, type DrawerShow } from "../drawer";
import { handleOf, hasArchivedEnd, sessionLabel, threadName } from "../state";
import { useProject } from "./context";
import { t } from "./i18n";
import type { ChatLayout } from "./ChatLayout";
import Conversation, { type ConversationActions } from "./Conversation";
import SessionName from "./SessionName";
import RestoreTaskButton from "./RestoreTaskButton";
import { saysPause, stateText, toneOf } from "./TaskCard";
import WorkflowPause, { StopRun } from "./WorkflowPause";

interface Props extends ConversationActions {
  task: BoardTask;
  activity: Record<string, import("../api").SessionActivity>;
  now: Date;
  onClose: () => void;
  onMarkDone: () => void;
  actions: JSX.Element;
  details: JSX.Element;
}

export default function TaskDrawer(props: Props) {
  const project = useProject();
  const [view, setView] = createSignal(openTask(props.task));
  const [expanded, setExpanded] = createSignal(false);
  const bots = createMemo(project.bots.list);
  const sessions = createMemo(project.sessions.list);
  const threads = createMemo(project.threads.list);
  const task = () => props.task;
  const title = () => sessionLabel(task().root, sessions(), bots(), t);
  const full = () => fullChatOf(view());
  const shown = () => view().show;
  function show(next: DrawerShow) { setView(current => ({ ...current, show: next })); }
  createEffect(() => drawerAfter(view(), sessions(), threads()), next => {
    if (!next) props.onClose();
    else if (next !== view()) setView(next);
  });
  const handoffs = () => handoffsOf(task().members, task().column === "done" ? threads() :
    threads().filter(thread => !hasArchivedEnd(thread, sessions())));
  const selected = () => {
    const current = shown();
    return current.kind === "session" ? current.id : null;
  };
  const trail = createMemo(() => {
    const entries = trailOf(task());
    return expanded() ? { shown: entries, more: 0 } : trailView(entries, selected() ?? task().holder.id);
  });
  const layout = (content: JSX.Element, chat?: ChatLayout) =>
    <aside class="drawer" aria-label={title()}>
      <header class="drawer-header">
        <div class="drawer-top">
          <h2 class="drawer-title" title={title()}><SessionName session={task().root} label={title()} onError={props.onError} /></h2>
          <button class="icon-button drawer-icon" disabled={!full()} aria-label={t("board.openFull")} title={t("board.openFull")}
            onClick={() => { const selection = full(); if (selection) props.onOpen(selection); }}>
            <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true" class="stroke-glyph">
              <path d="M10 2.5h3.5V6M13.5 2.5L9 7M6 13.5H2.5V10M2.5 13.5L7 9" />
            </svg>
          </button>
          {task().column === "done" ?
            <RestoreTaskButton workItemId={task().workItem?.id} taskId={task().id} onError={props.onError} /> :
            <button disabled={task().workItem?.state !== "finished"} onClick={props.onMarkDone}>{t("board.markDone")}</button>}
          <button class="icon-button drawer-icon" aria-label={t("board.close")} title={t("board.close")} onClick={props.onClose}>
            <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true" class="stroke-glyph"><path d="M4 4l8 8M12 4l-8 8" /></svg>
          </button>
        </div>
        <div class="drawer-meta">
          <ol class="trail">
            <For each={trail().shown}>{({session,n}) => {
              const bot = () => project.bots.byId[session.bot_id];
              const handle = () => handleOf(bots(), session.bot_id) ?? t("thread.deletedBot");
              const needs = () => task().needing.find(entry => entry.id === session.id)?.kind;
              return <li class="trail-entry"><button class={selected() === session.id ? "trail-who selected" : "trail-who"}
                aria-current={selected() === session.id ? "true" : undefined} onClick={() => show({kind:"session", id:session.id})}>
                {bot() && <span class="avatar small" style={{ background:bot().color, color:avatarTextColor(bot().color) }}
                  aria-hidden="true">{bot().display_name.slice(0,1).toUpperCase()}</span>}
                <span class="trail-name">{n === null ? handle() : `${handle()} · ${n}`}</span>
                {needs() ? <span class={`state-dot ${toneOf(needs()!)}`} role="img" aria-label={t("board.memberNeedsYou")} title={t("board.memberNeedsYou")} />
                  : session.id === task().holder.id && <span class={`state-dot ${toneOf(task().kind)}`} aria-hidden="true" />}
                {isUnread([session], props.activity) && <span class="unread-dot" role="img" aria-label={t("board.unread")} title={t("board.unread")} />}
              </button></li>;
            }}</For>
            {trail().more > 0 && <li class="trail-entry trail-more"><button class="trail-who" onClick={() => setExpanded(true)}>{t("board.more",{n:trail().more})}</button></li>}
          </ol>
          <button class={selected() ? "drawer-handoffs" : "drawer-handoffs selected"} aria-pressed={selected() ? "false" : "true"}
            onClick={() => show({kind:"handoffs"})}>{t("board.handoffs")}</button>
          <div class="drawer-status">
            {chat && <div class="drawer-session-meta">{chat.metadata}</div>}
            <span class={`task-state ${toneOf(task().kind)}`}><span class={`state-dot ${toneOf(task().kind)}`} aria-hidden="true" />
              {chat && <span>{t("board.taskStatus")}</span>}{stateText(task(), props.now, t)}
            </span>
          </div>
        </div>
      </header>
      {(props.actions || chat) && <div class="drawer-toolbar">{props.actions}
        {chat && <div class="drawer-session-actions">{chat.actions}</div>}
      </div>}
      <Show when={task().column !== "done" && task().workflow}>{run => <>
        {run().status === "paused" && <WorkflowPause glance={run()} headline={!saysPause(task())} onError={props.onError} />}
        {run().status === "running" && <StopRun glance={run()} onError={props.onError} />}
      </>}</Show>
      <div class="drawer-body">{props.details}{content}</div>
    </aside>;
  return <Show keyed when={full()} fallback={layout(
    <Show when={handoffs().length} fallback={<p class="muted empty drawer-note">{t("board.noHandoffs")}</p>}>
      <ul class="resource-list drawer-list"><For each={handoffs()}>{thread =>
        <li><button class="resource-row" onClick={() => show({kind:"thread", id:thread.id})}>
          <strong>{threadName(thread, sessions(), bots(), t)}</strong>
        </button></li>}
      </For></ul>
    </Show>
  )}>{selection => {
    const archived = task().column === "done";
    const content = <Conversation {...props} selection={selection} archived={archived}
      renderLayout={chat => layout(chat.content, chat)} />;
    return archived && selection.kind === "session" ? layout(content) : content;
  }}</Show>;
}
