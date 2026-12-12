import { t } from "./i18n";
import { Icon } from "./ui";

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

export default function Rail(props: Props) {
  const rowClass = (selected: boolean) => (selected ? "bot-row selected" : "bot-row");
  const tip = (text: string) => ({ "aria-label": text, title: text });
  return (
    <nav class="sidebar collapsed">
      {props.onOverview && (
        <button
          class={rowClass(!!props.overviewOpen) + " rail-overview"}
          onClick={props.onOverview}
          {...tip(t("overview.title"))}
        >
          <Icon name="overview" />
        </button>
      )}
      <button class={rowClass(props.boardOpen) + " rail-board"} onClick={props.onBoard} {...tip(t("sidebar.board"))}>
        <Icon name="board" />
      </button>
      <button
        class={rowClass(props.botsOpen)}
        onClick={props.onBots}
        aria-current={props.botsOpen ? "page" : undefined}
        {...tip(t("bots.title"))}
      >
        <Icon name="bot" />
      </button>
      <div class="sidebar-footer">
        <button class={rowClass(props.workflowsOpen)} onClick={props.onWorkflows} {...tip(t("sidebar.workflows"))}>
          <Icon name="workflow" />
        </button>
        <button class={rowClass(props.tasksOpen)} onClick={props.onTasks} {...tip(t("sidebar.tasks"))}>
          <Icon name="schedule" />
        </button>
        <button class={rowClass(props.archiveOpen)} onClick={props.onArchive} {...tip(t("sidebar.archive"))}>
          <Icon name="archive" />
        </button>
        <button class={rowClass(props.settingsOpen)} onClick={props.onSettings} {...tip(t("sidebar.settings"))}>
          <Icon name="settings" />
        </button>
      </div>
    </nav>
  );
}
