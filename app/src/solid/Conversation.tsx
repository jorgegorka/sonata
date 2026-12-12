import { createSignal, createEffect, createMemo, onCleanup, onSettled, Show } from "solid-js";
import { EMPTY_DRAFT } from "../drafts";
import { failUnless } from "../errors";
import { hasArchivedEnd, isArchived, removalCount, sessionLabel } from "../state";
import type { Selection } from "../selection";
import type { Proposal } from "../proposals";
import { t } from "./i18n";
import { OpenLinkContext, useProject } from "./context";
import type { RenderChatLayout } from "./ChatLayout";
import Chat from "./Chat";
import ThreadView from "./ThreadView";
import ArchivedSessionView from "./ArchivedSessionView";

export interface ConversationActions {
  onError: (error: unknown) => void;
  onEdit: (id: string) => void;
  onOpen: (selection: Selection) => void;
  onBack: (destination: "archive" | "board" | "overview") => void;
  onBrowser: (selection: Selection, url?: string) => void;
  onProposal?: (proposal: Proposal) => void;
  browserOpen?: boolean;
  focusSession?: string;
  onArchiving?: (id: string | null) => void;
}

export default function Conversation(
  props: ConversationActions & {
    selection: Selection;
    renderLayout?: RenderChatLayout;
    archived?: boolean;
  },
) {
  const project = useProject();
  const { api, messages, drafts, updateDraft } = project;
  // The host keys this owner by selection, so late file picks and sends
  // always target the conversation in which the operation started.
  const selection = props.selection;
  const id = selection.id;
  const sessions = createMemo(project.sessions.list);
  const bots = createMemo(project.bots.list);
  const session = () => project.sessions.byId[id];
  const bot = () => project.bots.byId[session()?.bot_id];
  const thread = () => project.threads.byId[id];
  const [savingArchive, setSavingArchive] = createSignal(false);
  const archived = () =>
    props.archived ||
    (selection.kind === "thread"
      ? !!thread() && hasArchivedEnd(thread(), sessions())
      : !savingArchive() && !!session() && isArchived(session()));
  const label = () => sessionLabel(session(), sessions(), bots(), t);
  const embedded = !!props.renderLayout;
  let alive = true;
  onCleanup(() => {
    alive = false;
    if (savingArchive()) props.onArchiving?.(null);
  });
  onSettled(() => {
    project.openConversation(id, selection.kind === "thread");
    return () => project.openConversation(null);
  });
  const seenCount = createMemo(() =>
    selection.kind === "session" && session() && !archived() ? (messages[id]?.length ?? 0) : null,
  );
  createEffect(seenCount, (count) => {
    if (count !== null) void api.markSessionSeen(id).catch(failUnless("sessionNotFound", props.onError));
  });
  const removed = (ids: string[]) => {
    for (const key of ids) updateDraft(key, () => EMPTY_DRAFT);
    if (!embedded && alive) props.onBack(archived() ? "archive" : "overview");
  };
  const shared = {
    get messages() {
      return messages[id] ?? [];
    },
    onError: props.onError,
    get browserOpen() {
      return !embedded && !!props.browserOpen;
    },
    onToggleBrowser: () => props.onBrowser(selection),
  };
  return (
    <OpenLinkContext value={(url) => props.onBrowser(selection, url)}>
      <Show when={selection.kind === "thread" && thread()}>
        <ThreadView
          {...shared}
          thread={thread()}
          bots={bots()}
          sessions={sessions()}
          onBackToArchive={!embedded && archived() ? () => props.onBack("archive") : undefined}
          onBack={!embedded && !archived() ? () => props.onBack("board") : undefined}
          readOnly={archived()}
          renderLayout={props.renderLayout}
        />
      </Show>
      <Show when={selection.kind === "session" && session() && bot()}>
        <Show
          when={!archived()}
          fallback={
            <ArchivedSessionView
              {...shared}
              session={session()}
              bot={bot()}
              embedded={embedded}
              label={label()}
              cascade={removalCount(sessions(), id)}
              onRemoved={removed}
              onBack={() => props.onBack("archive")}
            />
          }
        >
          <Chat
            {...shared}
            bot={bot()}
            session={session()}
            label={label()}
            cascade={removalCount(sessions(), id)}
            onSent={() => {}}
            onRemoved={removed}
            onArchive={async () => {
              if (embedded) {
                await api.archiveSession(id);
                return;
              }
              setSavingArchive(true);
              props.onArchiving?.(id);
              try {
                await api.archiveSession(id);
                if (alive) props.onBack("overview");
              } finally {
                if (alive) {
                  setSavingArchive(false);
                  props.onArchiving?.(null);
                }
              }
            }}
            focusComposer={props.focusSession === id}
            onEdit={() => props.onEdit(bot().id)}
            draft={drafts[id] ?? EMPTY_DRAFT}
            onDraftChange={(change) => updateDraft(id, change)}
            onBack={embedded ? undefined : () => props.onBack("board")}
            renderLayout={props.renderLayout}
            onProposal={props.onProposal}
          />
        </Show>
      </Show>
    </OpenLinkContext>
  );
}
