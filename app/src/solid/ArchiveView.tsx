import { createMemo } from "solid-js";
import { language, t } from "./i18n";
import { PageHeader } from "./ui";

import type { BotView, SessionView, ThreadSummary } from "../api";
import { archivedDate, archivedGroups, archivedThreads } from "../archive";
import { avatarTextColor } from "../colors";
import type { Selection } from "../selection";
import { sessionLabel, threadName } from "../state";

interface Props {
  bots: BotView[];
  sessions: SessionView[];
  threads: ThreadSummary[];
  onOpen: (selection: Selection) => void;
}

export default function ArchiveView(props: Props) {
  const groups = createMemo(() => archivedGroups(props.bots, props.sessions));
  const archived = createMemo(() => archivedThreads(props.threads, props.sessions));
  return (
    <div class="page resource-page">
      <PageHeader title={t("archive.title")} description={t("archive.intro")} />
      {groups().length === 0 && archived().length === 0 && <p class="empty-state">{t("archive.empty")}</p>}
      {groups().map(({ bot, sessions: own }) => (
        <section class="archive-group">
          <h2 class="archive-bot">
            <span class="avatar" style={{ background: bot.color, color: avatarTextColor(bot.color) }}>
              {bot.display_name.slice(0, 1).toUpperCase()}
            </span>
            {bot.display_name}
          </h2>
          <ul class="resource-list">
            {own.map((s) => (
              <li>
                <button class="resource-row" onClick={() => props.onOpen({ kind: "session", id: s.id })}>
                  <strong>{sessionLabel(s, props.sessions, props.bots, t)}</strong>
                  <span class="muted">{t("archive.archivedOn", { date: archivedDate(s, language()) })}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
      {archived().length > 0 && (
        <section class="archive-group">
          <h2>{t("archive.threads")}</h2>
          <ul class="resource-list">
            {archived().map((th) => (
              <li>
                <button class="resource-row" onClick={() => props.onOpen({ kind: "thread", id: th.id })}>
                  <strong>{threadName(th, props.sessions, props.bots, t)}</strong>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
