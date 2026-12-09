import { Icon } from "./ui";
import { useTranslation } from "react-i18next";

interface Props {
  boardOpen: boolean;
  botsOpen: boolean;
  workflowsOpen: boolean;
  tasksOpen: boolean;
  archiveOpen: boolean;
  settingsOpen: boolean;
  onBoard: () => void;
  overviewOpen?: boolean;
  onOverview?: () => void;
  onBots: () => void;
  onWorkflows: () => void;
  onTasks: () => void;
  onArchive: () => void;
  onSettings: () => void;
}

export default function Rail({
  boardOpen,
  botsOpen,
  workflowsOpen,
  tasksOpen,
  archiveOpen,
  settingsOpen,
  onBoard,
  overviewOpen,
  onOverview,
  onBots,
  onWorkflows,
  onTasks,
  onArchive,
  onSettings,
}: Props) {
  const { t } = useTranslation();
  const rowClass = (selected: boolean) => (selected ? "bot-row selected" : "bot-row");
  const tip = (text: string) => ({ "aria-label": text, title: text });
  return (
    <nav className="sidebar collapsed">
      {onOverview && <button className={rowClass(!!overviewOpen) + " rail-overview"} onClick={onOverview} {...tip(t("overview.title"))}><Icon name="overview" /></button>}
      <button className={rowClass(boardOpen) + " rail-board"} onClick={onBoard} {...tip(t("sidebar.board"))}>
        <Icon name="board" />
      </button>
      <button className={rowClass(botsOpen)} onClick={onBots} aria-current={botsOpen ? "page" : undefined} {...tip(t("bots.title"))}>
        <Icon name="bot" />
      </button>
      <div className="sidebar-footer">
        <button className={rowClass(workflowsOpen)} onClick={onWorkflows} {...tip(t("sidebar.workflows"))}>
          <Icon name="workflow" />
        </button>
        <button className={rowClass(tasksOpen)} onClick={onTasks} {...tip(t("sidebar.tasks"))}>
          <Icon name="schedule" />
        </button>
        <button className={rowClass(archiveOpen)} onClick={onArchive} {...tip(t("sidebar.archive"))}>
          <Icon name="archive" />
        </button>
        <button className={rowClass(settingsOpen)} onClick={onSettings} {...tip(t("sidebar.settings"))}>
          <Icon name="settings" />
        </button>
      </div>
    </nav>
  );
}
