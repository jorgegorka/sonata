import { useTranslation } from "react-i18next";
import type { BotView, SessionView } from "../api";
import { avatarTextColor } from "../colors";
import { botWaits } from "../state";
import { Button, Icon, PageHeader } from "./ui";

interface Props {
  bots: BotView[];
  sessions: SessionView[];
  onOpen: (botId: string) => void;
  onNew: () => void;
}

export default function BotsView({ bots, sessions, onOpen, onNew }: Props) {
  const { t } = useTranslation();
  return (
    <div className="page bots-page">
      <PageHeader title={t("bots.title")} description={t("bots.intro")} actions={
        <Button variant="primary" onClick={onNew}><Icon name="plus" />{t("sidebar.newBot")}</Button>
      } />
      {bots.length === 0 && <p className="empty-state">{t("bots.empty")}</p>}
      <ul className="bots-grid">
        {bots.map((bot) => (
          <li key={bot.id}>
            <button type="button" className="bot-card" onClick={() => onOpen(bot.id)}>
              <span className="bot-card-heading">
                <span className="avatar" aria-hidden="true" style={{ background: bot.color, color: avatarTextColor(bot.color) }}>
                  {bot.display_name.slice(0, 1).toUpperCase()}
                </span>
                <span className="bot-card-identity">
                  <strong>{bot.display_name}</strong>
                  <span className="muted">@{bot.handle}</span>
                </span>
              </span>
              <span className="bot-card-config">
                <span>{t(`providers.${bot.provider}`)}</span>
                <span className="muted">{bot.model || t("bots.defaultModel")}</span>
              </span>
              <span className="bot-card-status">
                <span className="bot-card-indicator"><span className={`status-dot ${bot.status}`} aria-hidden="true" />{t(`status.${bot.status}`)}</span>
                {botWaits(sessions, bot.id) && <span className="bot-card-indicator"><span className="waiting-mark" aria-hidden="true" />{t("sidebar.waitingForYou")}</span>}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
